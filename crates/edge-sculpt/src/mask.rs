//! What a brush may not move: the flat side on the bed, sharp edges, and
//! what was painted over for protection.

use edge_measure::vec3::{Vec3, cross, distance, dot, sub, unit};
use edge_mesh::Mesh;

use crate::Sculpt;

/// How far from the lowest corner still counts as the bed, as a part of
/// the part's size, and how far such a face may lean, in degrees
/// (`detect_bed_contact`).
const BED_NEAR: f64 = 1e-4;
const BED_LEAN: f64 = 10.0;

/// "Edge angle" at first, and its bounds.
pub const EDGE_ANGLE: f64 = 60.0;

pub(crate) struct Masks {
    pub bed_on: bool,
    pub sharp_on: bool,
    pub angle: f64,
    /// Corners that may not move at all; empty if there are none.
    pub bed: Vec<bool>,
    pub sharp: Vec<bool>,
    /// How far each corner may move, 0 to 1; empty if nothing is painted.
    pub painted: Vec<f32>,
}

impl Default for Masks {
    fn default() -> Masks {
        Masks {
            bed_on: true,
            sharp_on: false,
            angle: EDGE_ANGLE,
            bed: Vec::new(),
            sharp: Vec::new(),
            painted: Vec::new(),
        }
    }
}

impl Masks {
    pub fn set(&mut self, other: &Masks) {
        (self.bed_on, self.sharp_on, self.angle) = (other.bed_on, other.sharp_on, other.angle);
    }

    /// Finds the bed side and the sharp edges anew.
    pub fn find(&mut self, mesh: &Mesh, at: &[Vec3], out: f64) {
        let facing = |t: &[u32; 3]| {
            let [a, b, c] = t.map(|c| at[c as usize]);
            unit(cross(sub(b, a), sub(c, a))).map(|n| n.map(|n| n * out))
        };
        let mut bounds = [[f64::MAX; 3], [f64::MIN; 3]];
        for corner in at {
            for axis in 0..3 {
                bounds[0][axis] = bounds[0][axis].min(corner[axis]);
                bounds[1][axis] = bounds[1][axis].max(corner[axis]);
            }
        }
        let near = bounds[0][2] + (BED_NEAR * distance(bounds[0], bounds[1])).max(1e-6);
        let lean = BED_LEAN.to_radians().cos();
        self.bed.clear();
        self.sharp.clear();
        let mut bed = vec![false; at.len()];
        for t in &mesh.triangles {
            if t.iter().all(|&c| at[c as usize][2] <= near)
                && facing(t).is_some_and(|n| -n[2] >= lean)
            {
                t.iter().for_each(|&c| bed[c as usize] = true);
            }
        }
        if bed.contains(&true) {
            self.bed = bed;
        }
        if !self.sharp_on {
            return;
        }
        // The faces about each corner, in turn: two that face further apart
        // than the angle make it sharp.
        let turn = self.angle.to_radians().cos();
        let mut faces: Vec<Vec<Vec3>> = vec![Vec::new(); at.len()];
        let mut sharp = vec![false; at.len()];
        for t in &mesh.triangles {
            let Some(n) = facing(t) else { continue };
            for &c in t {
                let (faces, sharp) = (&mut faces[c as usize], &mut sharp[c as usize]);
                if *sharp || faces.iter().any(|&other| dot(other, n) < turn) {
                    *sharp = true;
                } else if !faces.iter().any(|&other| dot(other, n) > 1.0 - 1e-12) {
                    faces.push(n);
                }
            }
        }
        if sharp.contains(&true) {
            self.sharp = sharp;
        }
    }

    /// How far a corner may move, 0 to 1 (`effective_mask`).
    pub fn free(&self, corner: usize) -> f64 {
        let held = |on: bool, mask: &[bool]| on && mask.get(corner).is_some_and(|held| *held);
        if held(self.bed_on, &self.bed) || held(self.sharp_on, &self.sharp) {
            return 0.0;
        }
        self.painted
            .get(corner)
            .map_or(1.0, |free| f64::from(*free))
    }
}

impl Sculpt {
    /// "Protect bed contact" and "Protect sharp edges", from how many
    /// degrees on.
    pub fn protect(&mut self, bed: bool, sharp: Option<f64>) {
        self.masks.bed_on = bed;
        self.masks.sharp_on = sharp.is_some();
        self.masks.angle =
            (sharp.filter(|a| a.is_finite())).map_or(self.masks.angle, |a| a.clamp(10.0, 170.0));
        self.masks.find(&self.mesh, &self.at, self.out);
    }

    /// Whether there is a flat side on the bed.
    pub fn on_bed(&self) -> bool {
        !self.masks.bed.is_empty()
    }

    /// Whether anything is painted over for protection.
    pub fn masked(&self) -> bool {
        self.masks.painted.iter().any(|free| *free < 1.0)
    }

    pub fn clear_mask(&mut self) {
        self.masks.painted.clear();
    }

    /// How much each corner of a triangle is held back, 0 to 1.
    pub fn held(&self, triangle: usize) -> [f32; 3] {
        self.mesh.triangles[triangle].map(|c| (1.0 - self.masks.free(c as usize)) as f32)
    }
}
