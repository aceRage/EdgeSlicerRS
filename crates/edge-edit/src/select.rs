//! The edges and faces of a mesh, and what of them belongs together.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use edge_measure::vec3::{Vec3, along, cross, dot, length, scale, sub, unit};
use edge_mesh::{Mesh, Transform};

/// The largest face that is looked for, in triangles (`max_facets`).
const MOST_TRIANGLES: usize = 200_000;

/// An edge of the mesh and the triangles it belongs to.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Edge {
    pub ends: [u32; 2],
    /// The first two of them.
    pub faces: [u32; 2],
    pub count: u32,
}

/// A mesh as it stands in the scene, with its edges (`MeshTopology`).
pub struct Seen {
    pub mesh: Arc<Mesh>,
    pub placed: Transform,
    pub(crate) at: Vec<Vec3>,
    /// The way each triangle faces; none for one without an area.
    pub(crate) faces: Vec<Option<Vec3>>,
    pub(crate) edges: Vec<Edge>,
    /// The edge on each side of each triangle.
    pub(crate) of: Vec<[u32; 3]>,
}

/// How a face is grown from a triangle, angles in degrees (`RegionParams`).
#[derive(Clone, Copy, Debug)]
pub enum Grow {
    /// All that faces the same way, within an angle.
    Flat { within: f64 },
    /// What bends by no more than `step` from a triangle to the next and
    /// `total` from the first.
    Curved { step: f64, total: f64 },
}

/// A face (`FaceRegion`).
#[derive(Clone, Debug)]
pub struct Region {
    /// Its triangles, in the mesh's order.
    pub triangles: Vec<u32>,
    /// The way it faces in the scene, one long.
    pub normal: Vec3,
    pub middle: Vec3,
    /// In mm².
    pub area: f64,
}

/// Edges that run on from one another (`EdgeChain`).
#[derive(Clone, Debug, PartialEq)]
pub struct Chain {
    pub edges: Vec<u32>,
    /// The mesh's corners along it, one more than edges, or as many for a
    /// chain that comes round.
    pub corners: Vec<u32>,
    pub closed: bool,
}

/// The angle between two directions, each one long, in degrees.
pub(crate) fn turn(a: Vec3, b: Vec3) -> f64 {
    length(cross(a, b)).atan2(dot(a, b)).to_degrees()
}

impl Seen {
    /// None where the part is flattened to nothing.
    pub fn new(mesh: Arc<Mesh>, placed: &Transform) -> Option<Self> {
        placed.inverse()?;
        let at: Vec<Vec3> = (mesh.vertices.iter())
            .map(|corner| placed.apply(corner.map(f64::from)))
            .collect();
        let out = if placed.is_mirrored() { -1.0 } else { 1.0 };
        let mut faces = Vec::with_capacity(mesh.triangles.len());
        let mut edges: Vec<Edge> = Vec::new();
        let mut known: HashMap<[u32; 2], u32> = HashMap::new();
        let mut of = Vec::with_capacity(mesh.triangles.len());
        for (t, ids) in mesh.triangles.iter().enumerate() {
            let [a, b, c] = ids.map(|id| at[id as usize]);
            faces.push(unit(scale(cross(sub(b, a), sub(c, a)), out)));
            of.push(std::array::from_fn(|side| {
                let ends = [ids[side], ids[(side + 1) % 3]];
                let key = [ends[0].min(ends[1]), ends[0].max(ends[1])];
                let number = *known.entry(key).or_insert_with(|| {
                    edges.push(Edge {
                        ends,
                        faces: [t as u32; 2],
                        count: 0,
                    });
                    edges.len() as u32 - 1
                });
                let edge = &mut edges[number as usize];
                if edge.count == 1 {
                    edge.faces[1] = t as u32;
                }
                edge.count += 1;
                number
            }));
        }
        Some(Self {
            mesh,
            placed: *placed,
            at,
            faces,
            edges,
            of,
        })
    }

    /// A triangle's corners where they stand.
    pub fn corners(&self, triangle: u32) -> Option<[Vec3; 3]> {
        let ids = self.mesh.triangles.get(triangle as usize)?;
        Some(ids.map(|id| self.at[id as usize]))
    }

    pub(crate) fn ends(&self, edge: u32) -> [Vec3; 2] {
        let ends = self.edges[edge as usize].ends;
        ends.map(|end| self.at[end as usize])
    }

    /// How far the two faces at an edge turn from one another, in degrees:
    /// 0 on a flat face, 90 at a cube's edge, 180 where there is only one
    /// (`edge_dihedral_deg`). None where more than two meet.
    pub fn bend(&self, edge: u32) -> Option<f64> {
        let edge = self.edges.get(edge as usize)?;
        match edge.count {
            1 => Some(180.0),
            2 => {
                let [a, b] = edge.faces.map(|face| self.faces[face as usize]);
                Some(turn(a?, b?))
            }
            _ => None,
        }
    }

    /// The edge nearest to a place on a triangle that bends by `bend`
    /// degrees or more, and how far it is: of those about the flat face
    /// the triangle is of, not only of its own, which are often all lines
    /// across that face (`nearest_edge_of_facet`).
    pub fn nearest_edge(&self, triangle: usize, place: Vec3, bend: f64) -> Option<(u32, f64)> {
        let face = self.region(triangle, Grow::Flat { within: 1.0 })?;
        (face.triangles.iter())
            .flat_map(|&t| self.of[t as usize])
            .filter(|&edge| self.bend(edge).is_some_and(|own| own >= bend))
            .map(|edge| {
                let [a, b] = self.ends(edge);
                let way = sub(b, a);
                let long = dot(way, way);
                let part = if long > 0.0 {
                    (dot(sub(place, a), way) / long).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                (edge, length(sub(place, along(a, way, part))))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
    }

    /// The face a triangle is of (`grow_face_region`).
    pub fn region(&self, first: usize, grow: Grow) -> Option<Region> {
        let start = (*self.faces.get(first)?)?;
        let mut seen = HashSet::from([first as u32]);
        let mut open = vec![first as u32];
        let mut triangles = Vec::new();
        while let Some(t) = open.pop() {
            triangles.push(t);
            if triangles.len() >= MOST_TRIANGLES {
                break;
            }
            let own = self.faces[t as usize].unwrap_or(start);
            for &edge in &self.of[t as usize] {
                let edge = &self.edges[edge as usize];
                let next = edge.faces[usize::from(edge.faces[0] == t)];
                // Not over an edge that more than two share: what lies on
                // the other side is anyone's guess.
                if edge.count != 2 || seen.contains(&next) {
                    continue;
                }
                let Some(way) = self.faces[next as usize] else {
                    continue;
                };
                let fits = match grow {
                    Grow::Flat { within } => turn(start, way) <= within,
                    Grow::Curved { step, total } => {
                        turn(own, way) <= step && turn(start, way) <= total
                    }
                };
                if fits {
                    seen.insert(next);
                    open.push(next);
                }
            }
        }
        triangles.sort_unstable();
        let (mut sum, mut middle, mut area) = ([0.0; 3], [0.0; 3], 0.0);
        for &t in &triangles {
            let [a, b, c] = self.mesh.triangles[t as usize].map(|id| self.at[id as usize]);
            let own = length(cross(sub(b, a), sub(c, a))) / 2.0;
            sum = along(sum, self.faces[t as usize].unwrap_or(start), own);
            for corner in [a, b, c] {
                middle = along(middle, corner, own / 3.0);
            }
            area += own;
        }
        Some(Region {
            triangles,
            normal: unit(sum).unwrap_or(start),
            middle: if area > 0.0 {
                scale(middle, 1.0 / area)
            } else {
                self.at[self.mesh.triangles[first][0] as usize]
            },
            area,
        })
    }

    /// The lines about a face, end after end.
    pub fn outline(&self, face: &Region) -> Vec<Vec3> {
        let within: HashSet<u32> = face.triangles.iter().copied().collect();
        (face.triangles.iter())
            .flat_map(|&t| self.of[t as usize])
            .filter(|&edge| {
                let own = &self.edges[edge as usize];
                own.count != 2 || own.faces.iter().any(|t| !within.contains(t))
            })
            .flat_map(|edge| self.ends(edge))
            .collect()
    }

    /// The lines of a chain, end after end.
    pub fn lines(&self, chain: &Chain) -> Vec<Vec3> {
        (chain.edges.iter())
            .flat_map(|&edge| self.ends(edge))
            .collect()
    }

    /// The chain an edge is of: gone on with at both ends while there is
    /// one other edge that bends by `bend` or more and runs on within
    /// `on`, both in degrees (`grow_edge_chain`). None for an edge that is
    /// flatter than that.
    pub fn chain(&self, edge: u32, bend: f64, on: f64) -> Option<Chain> {
        let is_edge = |edge: u32| self.bend(edge).is_some_and(|own| own >= bend);
        if !is_edge(edge) {
            return None;
        }
        let mut at: HashMap<u32, Vec<u32>> = HashMap::new();
        for number in (0..self.edges.len() as u32).filter(|edge| is_edge(*edge)) {
            for end in self.edges[number as usize].ends {
                at.entry(end).or_default().push(number);
            }
        }
        let other = |edge: u32, corner: u32| {
            let ends = self.edges[edge as usize].ends;
            ends[usize::from(ends[0] == corner)]
        };
        let way = |from: u32, to: u32| unit(sub(self.at[to as usize], self.at[from as usize]));
        let next = |edge: u32, corner: u32| -> Option<u32> {
            let [a, b] = at.get(&corner)?[..] else {
                return None;
            };
            let next = if a == edge { b } else { a };
            let here = way(other(edge, corner), corner)?;
            let there = way(corner, other(next, corner))?;
            (turn(here, there) <= on).then_some(next)
        };
        let [first, mut corner] = self.edges[edge as usize].ends;
        let (mut edges, mut corners) = (vec![edge], vec![first, corner]);
        let mut used = HashSet::from([edge]);
        while let Some(more) = next(edges[edges.len() - 1], corner) {
            if !used.insert(more) {
                corners.pop();
                return Some(Chain {
                    edges,
                    corners,
                    closed: true,
                });
            }
            corner = other(more, corner);
            edges.push(more);
            corners.push(corner);
        }
        let (mut before, mut corner, mut edge) = (Vec::new(), first, edge);
        while let Some(more) = next(edge, corner).filter(|more| used.insert(*more)) {
            corner = other(more, corner);
            edge = more;
            before.push((more, corner));
        }
        before.reverse();
        Some(Chain {
            edges: (before.iter().map(|(edge, _)| *edge))
                .chain(edges)
                .collect(),
            corners: (before.iter().map(|(_, corner)| *corner))
                .chain(corners)
                .collect(),
            closed: false,
        })
    }
}
