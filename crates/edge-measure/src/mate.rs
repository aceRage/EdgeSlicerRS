//! How a part is moved in the scene to meet another: the moves of
//! GLGizmoMeasure.cpp (`set_distance`, `set_to_parallel`,
//! `set_to_center_coincidence`, `set_to_reverse_rotation`,
//! `set_to_around_center_of_faces`, `set_parallel_distance`). Each answers
//! what to do to the part after its place in the scene; none scales or
//! shears it.

use edge_mesh::Transform;

use crate::vec3::{Vec3, along, cross, dot, scale, square_to, sub, unit};

/// A turn by `angle` (radians) about the line through `at` along `axis`
/// (one long).
pub fn turn(at: Vec3, axis: Vec3, angle: f64) -> Transform {
    let (sin, cos) = angle.sin_cos();
    let mut out = Transform::IDENTITY;
    for (i, row) in out.rows.iter_mut().take(3).enumerate() {
        let mut e = [0.0; 3];
        e[i] = 1.0;
        // Rodrigues' formula.
        let around = cross(axis, e);
        let on = dot(axis, e) * (1.0 - cos);
        *row = std::array::from_fn(|k| e[k] * cos + around[k] * sin + axis[k] * on);
    }
    let moved = out.apply(at);
    out.rows[3] = sub(at, moved);
    out
}

/// The least turn about `at` that takes the direction `from` to `to`.
fn turn_to(at: Vec3, from: Vec3, to: Vec3) -> Transform {
    let across = cross(from, to);
    let axis = unit(across)
        .filter(|_| dot(across, across) > 1e-20)
        .unwrap_or_else(|| square_to(from));
    turn(
        at,
        axis,
        dot(across, axis).atan2(dot(from, to).clamp(-1.0, 1.0)),
    )
}

/// "Parallel": what faces `normal` turned about `at` (the part's own
/// origin) to face against `fixed`. Nothing to do when it runs along it
/// already, either way round.
pub fn parallel(fixed: Vec3, normal: Vec3, at: Vec3) -> Option<Transform> {
    (dot(fixed, normal).abs() < 1.0 - 1e-10).then(|| turn_to(at, normal, scale(fixed, -1.0)))
}

/// "Center coincidence": turned to face the other, then moved so that the
/// two middles are at one place.
pub fn face_to_face(fixed: (Vec3, Vec3), moving: (Vec3, Vec3)) -> Transform {
    let turned = turn_to(moving.1, moving.0, scale(fixed.0, -1.0));
    turned.then(&Transform::translation(sub(fixed.1, moving.1)))
}

/// "Flip by Face 2": half a turn about a line in the face.
pub fn flip(face: (Vec3, Vec3)) -> Transform {
    turn(face.1, square_to(face.0), std::f64::consts::PI)
}

/// "Rotate" of the pair put together: about the face's own normal.
pub fn spin(face: (Vec3, Vec3), angle: f64) -> Transform {
    turn(face.1, face.0, angle)
}

/// Moved along the fixed face's normal until it is `wanted` in front of it.
pub fn apart(fixed: (Vec3, Vec3), at: Vec3, wanted: f64) -> Transform {
    let is = dot(sub(at, fixed.1), fixed.0);
    Transform::translation(along([0.0; 3], fixed.0, wanted - is))
}
