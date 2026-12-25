//! A face pushed in or pulled out.

use edge_measure::vec3::{along, cross, distance, dot, length, sub};
use edge_mesh::Mesh;
use edge_mesh::boolean::check;

use crate::select::{Region, Seen};

/// Why a face was not pushed (`TranslateStatus`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PushError {
    /// There is nothing to push.
    Nothing,
    /// The face is all there is of the part.
    Whole,
    /// Farther than the part is large.
    TooFar,
    /// The part would run through itself.
    Crosses,
}

/// The mesh with a face moved by `by` millimetres the way it faces, and
/// what is about it stretched along (`translate_region`). The triangles
/// stay the same ones, so what is painted on them stays.
///
/// A mesh that ran through itself before may do so after: the reference
/// refuses every push of such a one.
pub fn push(seen: &Seen, region: &Region, by: f64) -> Result<Mesh, PushError> {
    if region.triangles.is_empty() || by == 0.0 || !by.is_finite() {
        return Err(PushError::Nothing);
    }
    if region.triangles.len() >= seen.mesh.triangles.len() {
        return Err(PushError::Whole);
    }
    let mut bounds = [[f64::MAX; 3], [f64::MIN; 3]];
    for corner in &seen.at {
        for axis in 0..3 {
            bounds[0][axis] = bounds[0][axis].min(corner[axis]);
            bounds[1][axis] = bounds[1][axis].max(corner[axis]);
        }
    }
    let back = seen.placed.inverse().ok_or(PushError::Nothing)?;
    if by.abs() > distance(bounds[0], bounds[1]) {
        return Err(PushError::TooFar);
    }
    let mut moved = vec![false; seen.at.len()];
    for &t in &region.triangles {
        for corner in seen.mesh.triangles[t as usize] {
            moved[corner as usize] = true;
        }
    }
    let mut mesh = Mesh::clone(&seen.mesh);
    let mut at = seen.at.clone();
    for (corner, _) in moved.iter().enumerate().filter(|(_, moved)| **moved) {
        at[corner] = along(at[corner], region.normal, by);
        mesh.vertices[corner] = back.apply(at[corner]).map(|c| c as f32);
    }
    // A face pushed out at the far side turns what is about it inside out,
    // which no triangle has to run through another for.
    let turned = (mesh.triangles.iter().enumerate()).any(|(t, ids)| {
        let on = ids.map(|id| moved[id as usize]);
        let Some(was) = seen.faces[t].filter(|_| on[0] != on[1] || on[1] != on[2]) else {
            return false;
        };
        let [a, b, c] = ids.map(|id| at[id as usize]);
        let out = if seen.placed.is_mirrored() { -1.0 } else { 1.0 };
        let now = cross(sub(b, a), sub(c, a));
        dot(now, was) * out <= 1e-9 * length(now).max(1e-9)
    });
    if turned {
        return Err(PushError::Crosses);
    }
    if check::self_intersects(&mesh) && !check::self_intersects(&seen.mesh) {
        return Err(PushError::Crosses);
    }
    Ok(mesh)
}
