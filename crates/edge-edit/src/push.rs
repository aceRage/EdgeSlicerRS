//! A face pushed in or pulled out.

use edge_measure::vec3::{along, distance};
use edge_mesh::Mesh;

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
    /// The part would be turned inside out.
    InsideOut,
}

/// The mesh with a face moved by `by` millimetres the way it faces, and
/// what is about it stretched along (`translate_region`). The triangles
/// stay the same ones, so what is painted on them stays.
///
/// The part may run through itself after, as it may in the reference
/// (`GLGizmoEdit::apply_push`): a face pushed past letters that stood on it
/// leaves them cut into it.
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
    for (corner, _) in moved.iter().enumerate().filter(|(_, moved)| **moved) {
        let to = along(seen.at[corner], region.normal, by);
        mesh.vertices[corner] = back.apply(to).map(|c| c as f32);
    }
    // Pushed out at the far side there is nothing left of the part.
    let (was, now) = (seen.mesh.signed_volume(), mesh.signed_volume());
    if was != 0.0 && now * was.signum() <= 1e-6 * was.abs() {
        return Err(PushError::InsideOut);
    }
    Ok(mesh)
}
