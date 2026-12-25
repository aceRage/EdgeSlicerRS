//! A mesh shaped by brushes, as the reference's "Sculpt" tool does
//! (MeshSculpt.cpp): only corners move, so the triangles stay the same
//! ones and what is painted on them stays.
//!
//! Everything is seen as the part stands in the scene, so a brush is round
//! on a part scaled unevenly too, and what rests on the bed is what rests
//! there as the part is turned. The reference works in the part's own
//! frame: its brush is an ellipsoid there, and it looks for the bed at the
//! side that was the lowest before the part was turned.

mod brush;
mod mask;
mod stroke;
mod subdivide;

#[cfg(test)]
mod tests;

use std::sync::Arc;

use edge_measure::vec3::{Vec3, add, cross, distance, sub, unit};
use edge_mesh::{Mesh, Transform, raycast::Tree};

pub use brush::{Brush, Kind, Plane, falloff};
pub use stroke::{Ray, Settings, Stroke, Tool};
pub use subdivide::{MOST_TRIANGLES, subdivided};

/// A part being sculpted.
pub struct Sculpt {
    /// The mesh as the last stroke left it, in the part's own frame.
    mesh: Arc<Mesh>,
    placed: Transform,
    back: Transform,
    /// The corners in the scene, as the running stroke has them.
    at: Vec<Vec3>,
    /// The way each corner faces, out of the part.
    normals: Vec<Vec3>,
    /// The triangles about each corner: those of corner `c` are
    /// `about[starts[c]..starts[c + 1]]`.
    starts: Vec<u32>,
    about: Vec<u32>,
    /// -1 for a part that is mirrored, whose triangles wind the other way.
    out: f64,
    /// The mesh at the start of the stroke, for sight lines.
    tree: Tree,
    masks: mask::Masks,
    /// What the stroke moved.
    moved: Vec<bool>,
    /// Which triangles were met in this step, by its number.
    met: Vec<u32>,
    step: u32,
}

impl Sculpt {
    /// None for a part flattened to nothing.
    pub fn new(mesh: Arc<Mesh>, placed: &Transform) -> Option<Sculpt> {
        let back = placed.inverse()?;
        let at: Vec<Vec3> = (mesh.vertices.iter())
            .map(|v| placed.apply(v.map(f64::from)))
            .collect();
        if at.iter().flatten().any(|c| !c.is_finite()) {
            return None;
        }
        let mut starts = vec![0u32; at.len() + 1];
        for &c in mesh.triangles.iter().flatten() {
            starts[c as usize + 1] += 1;
        }
        for c in 0..at.len() {
            starts[c + 1] += starts[c];
        }
        let mut next = starts.clone();
        let mut about = vec![0; mesh.triangles.len() * 3];
        for (t, corners) in mesh.triangles.iter().enumerate() {
            for &c in corners {
                about[next[c as usize] as usize] = t as u32;
                next[c as usize] += 1;
            }
        }
        let mut sculpt = Sculpt {
            tree: Tree::new(&mesh),
            moved: vec![false; at.len()],
            met: vec![0; mesh.triangles.len()],
            normals: vec![[0.0, 0.0, 1.0]; at.len()],
            placed: *placed,
            out: if placed.is_mirrored() { -1.0 } else { 1.0 },
            masks: mask::Masks::default(),
            step: 0,
            mesh,
            back,
            at,
            starts,
            about,
        };
        for corner in 0..sculpt.at.len() {
            sculpt.normals[corner] = sculpt.normal(corner);
        }
        sculpt.masks.find(&sculpt.mesh, &sculpt.at, sculpt.out);
        Some(sculpt)
    }

    /// The mesh as the last stroke left it.
    pub fn mesh(&self) -> &Arc<Mesh> {
        &self.mesh
    }

    /// Whether this is that mesh, standing there.
    pub fn is(&self, mesh: &Arc<Mesh>, placed: &Transform) -> bool {
        Arc::ptr_eq(&self.mesh, mesh) && self.placed.rows == placed.rows
    }

    /// The corners of a triangle, in the part's own frame.
    pub fn corners(&self, triangle: usize) -> [[f32; 3]; 3] {
        self.mesh.triangles[triangle].map(|c| self.own(c as usize))
    }

    /// Where a corner is in the part's own frame. One that did not move is
    /// where it was, to the last bit.
    fn own(&self, corner: usize) -> [f32; 3] {
        if self.moved[corner] {
            self.back.apply(self.at[corner]).map(|c| c as f32)
        } else {
            self.mesh.vertices[corner]
        }
    }

    /// The stroke put into the mesh; false if it moved nothing. The next
    /// stroke starts from here.
    pub fn keep(&mut self) -> bool {
        if !self.moved.contains(&true) {
            return false;
        }
        let mut mesh = Mesh::clone(&self.mesh);
        for (corner, at) in mesh.vertices.iter_mut().enumerate() {
            *at = self.own(corner);
        }
        self.mesh = Arc::new(mesh);
        self.tree = Tree::new(&self.mesh);
        self.settle();
        self.masks.find(&self.mesh, &self.at, self.out);
        true
    }

    /// The stroke taken back. Answers the triangles it had changed.
    pub fn drop_stroke(&mut self) -> Vec<u32> {
        let under: Vec<(u32, f64)> = (self.moved.iter().enumerate())
            .filter(|(_, moved)| **moved)
            .map(|(corner, _)| (corner as u32, 0.0))
            .collect();
        let changed = self.touched(&under);
        self.settle();
        for corner in 0..self.at.len() {
            self.normals[corner] = self.normal(corner);
        }
        changed
    }

    fn settle(&mut self) {
        for (corner, moved) in self.moved.iter_mut().enumerate() {
            if std::mem::take(moved) {
                self.at[corner] = (self.placed).apply(self.mesh.vertices[corner].map(f64::from));
            }
        }
    }

    /// The same part after something else changed it: what was painted on
    /// for protection stays if the triangles are the same ones.
    pub fn follow(&mut self, last: &Sculpt) {
        self.masks.set(&last.masks);
        if self.mesh.triangles == last.mesh.triangles {
            self.masks.painted.clone_from(&last.masks.painted);
        }
        self.masks.find(&self.mesh, &self.at, self.out);
    }

    fn triangles_about(&self, corner: usize) -> &[u32] {
        &self.about[self.starts[corner] as usize..self.starts[corner + 1] as usize]
    }

    /// Twice a triangle's area, out of the part.
    fn facing(&self, triangle: u32) -> Vec3 {
        let [a, b, c] = self.mesh.triangles[triangle as usize].map(|c| self.at[c as usize]);
        cross(sub(b, a), sub(c, a)).map(|n| n * self.out)
    }

    /// The larger a triangle, the more it counts (`its_vertex_normals`).
    fn normal(&self, corner: usize) -> Vec3 {
        let sum = (self.triangles_about(corner).iter())
            .fold([0.0; 3], |sum, &t| add(sum, self.facing(t)));
        unit(sum).unwrap_or([0.0, 0.0, 1.0])
    }

    /// Where a line of sight meets the part as it was before the stroke.
    pub fn sight(&self, ray: Ray) -> Option<Vec3> {
        let from = self.back.apply(ray.from);
        let to = self.back.apply(add(ray.from, ray.way));
        let hit = (self.tree).hit(from, sub(to, from), (0.0, f64::MAX), &|_| true)?;
        Some(self.placed.apply(hit.point))
    }

    /// The corners within `radius` of a place, with how far they are.
    fn within(&self, place: Vec3, radius: f64) -> Vec<(u32, f64)> {
        (self.at.iter().enumerate())
            .filter_map(|(corner, &at)| {
                let far = distance(at, place);
                (far < radius).then_some((corner as u32, far))
            })
            .collect()
    }

    /// How long the edges are about a place, or everywhere: the mean
    /// (`local_edge_length`, `its_average_edge_length`).
    pub fn edges(&self, about: Option<(Vec3, f64)>) -> Option<f64> {
        let mut sum = (0.0, 0usize);
        let near = |t: &[u32; 3], (place, radius): (Vec3, f64)| {
            let corners = t.map(|c| self.at[c as usize]);
            (0..3).all(|axis| {
                let low = corners.iter().map(|c| c[axis]).fold(f64::MAX, f64::min);
                let high = corners.iter().map(|c| c[axis]).fold(f64::MIN, f64::max);
                low <= place[axis] + radius && high >= place[axis] - radius
            })
        };
        for t in &self.mesh.triangles {
            if about.is_some_and(|about| !near(t, about)) {
                continue;
            }
            for k in 0..3 {
                sum.0 += distance(self.at[t[k] as usize], self.at[t[(k + 1) % 3] as usize]);
                sum.1 += 1;
            }
        }
        (sum.1 > 0).then(|| sum.0 / sum.1 as f64)
    }
}
