//! What is picked (Measure.hpp `SurfaceFeature`).

use std::sync::Arc;

use edge_mesh::Transform;

use crate::between::{onto_edge, onto_plane};
use crate::vec3::{Vec3, add, cross, distance, scale, square_to, sub, unit};

/// A straight edge, from one end to the other.
pub type Edge = [Vec3; 2];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FaceKind {
    /// A flat face: every triangle joined to the one picked that faces the
    /// same way.
    Flat,
    /// The one triangle picked.
    Triangle,
    /// The gently curved patch round the triangle picked.
    Curve,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Face {
    pub kind: FaceKind,
    /// Out of the part, one long.
    pub normal: Vec3,
    pub centre: Vec3,
    /// Its triangles in the mesh.
    pub triangles: Arc<[u32]>,
    /// The straight edges round it.
    pub edges: Arc<[Edge]>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Feature {
    Point(Vec3),
    /// An edge; one of a regular polygon has the polygon's centre too.
    Edge(Edge, Option<Vec3>),
    Circle {
        centre: Vec3,
        normal: Vec3,
        radius: f64,
    },
    Face(Face),
}

impl Feature {
    /// Where it is once its mesh is put by `to`
    /// (`SurfaceFeature::translate`). A normal goes by the inverse, so
    /// that it stays square to its face whatever the mesh is scaled by.
    pub fn moved(&self, to: &Transform) -> Feature {
        match self {
            Feature::Point(at) => Feature::Point(to.apply(*at)),
            Feature::Edge(edge, centre) => Feature::Edge(
                edge.map(|end| to.apply(end)),
                centre.map(|centre| to.apply(centre)),
            ),
            Feature::Circle {
                centre,
                normal,
                radius,
            } => {
                let at = to.apply(*centre);
                let rim = add(*centre, scale(square_to(*normal), *radius));
                Feature::Circle {
                    centre: at,
                    normal: turned_normal(to, *normal),
                    radius: distance(to.apply(rim), at),
                }
            }
            Feature::Face(face) => Feature::Face(Face {
                kind: face.kind,
                normal: turned_normal(to, face.normal),
                centre: to.apply(face.centre),
                triangles: face.triangles.clone(),
                edges: (face.edges.iter())
                    .map(|edge| edge.map(|end| to.apply(end)))
                    .collect(),
            }),
        }
    }

    /// The centre that can be picked instead of it: a circle's, or that of
    /// the polygon an edge is of (`get_feature_offset`).
    pub fn centre(&self) -> Option<Vec3> {
        match self {
            Feature::Edge(_, centre) => *centre,
            Feature::Circle { centre, .. } => Some(*centre),
            Feature::Point(_) | Feature::Face(_) => None,
        }
    }

    /// Which way it faces and where: a face's normal and middle, a
    /// circle's axis and centre (`assembly_feature_dir_point`).
    pub fn facing(&self) -> Option<(Vec3, Vec3)> {
        match self {
            Feature::Face(face) => Some((face.normal, face.centre)),
            Feature::Circle { centre, normal, .. } => Some((*normal, *centre)),
            Feature::Point(_) | Feature::Edge(..) => None,
        }
    }

    /// The point of it nearest `at`: along an edge, round a circle, on a
    /// face's plane (which `at` is on already).
    pub fn nearest(&self, at: Vec3) -> Vec3 {
        match self {
            Feature::Point(is) => *is,
            Feature::Edge(edge, _) => onto_edge(at, *edge),
            Feature::Circle {
                centre,
                normal,
                radius,
            } => {
                let flat = sub(onto_plane(at, *centre, *normal), *centre);
                let way = unit(flat).unwrap_or_else(|| square_to(*normal));
                add(*centre, scale(way, *radius))
            }
            Feature::Face(face) if face.kind == FaceKind::Flat => {
                onto_plane(at, face.centre, face.normal)
            }
            Feature::Face(_) => at,
        }
    }

    /// The point it stands for in "Point and point assembly".
    pub fn point(&self) -> Option<Vec3> {
        match self {
            Feature::Point(at) => Some(*at),
            Feature::Circle { centre, .. } => Some(*centre),
            Feature::Edge(..) | Feature::Face(_) => None,
        }
    }
}

/// A face's normal once its mesh is put by `to`: by the inverse, turned
/// over, of what the mesh goes by.
fn turned_normal(to: &Transform, normal: Vec3) -> Vec3 {
    let [x, y, z] = [to.rows[0], to.rows[1], to.rows[2]];
    // The rows of the inverse turned over, times the determinant.
    let over = [cross(y, z), cross(z, x), cross(x, y)];
    let sign = to.determinant().signum();
    let out = (0..3).fold([0.0; 3], |sum, i| {
        add(sum, scale(over[i], normal[i] * sign))
    });
    unit(out).unwrap_or(normal)
}

/// Whether a point is where an edge's end is.
pub(crate) fn same_place(a: Vec3, b: Vec3) -> bool {
    sub(a, b).iter().all(|c| c.abs() < 1e-4)
}
