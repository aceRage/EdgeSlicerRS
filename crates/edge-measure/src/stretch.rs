//! What a transform does to a shape apart from turning and moving it.

use edge_mesh::Transform;

use crate::vec3::{Vec3, dot};

/// The unevenness of `to`: the part S of a turn after a stretch, where a
/// mesh has to be stretched by S before its circles and angles are looked
/// for, or a circle scaled to an ellipse would still count as one
/// (`detection_stretch`). None when `to` scales evenly (or squashes the
/// shape flat): the mesh as it is does then.
pub fn stretch(to: &Transform) -> Option<Transform> {
    let rows = [to.rows[0], to.rows[1], to.rows[2]];
    let square: [Vec3; 3] = std::array::from_fn(|i| std::array::from_fn(|j| dot(rows[i], rows[j])));
    let (values, axes) = eigen(square);
    let by = values.map(|v| v.max(0.0).sqrt());
    let (most, least) = (
        by.iter().fold(0.0f64, |a, b| a.max(*b)),
        by.iter().fold(f64::INFINITY, |a, b| a.min(*b)),
    );
    if least.is_nan() || least <= 1e-9 || most - least <= 1e-6 * most {
        return None;
    }
    let mut out = Transform::IDENTITY;
    for (i, row) in out.rows.iter_mut().take(3).enumerate() {
        for (j, cell) in row.iter_mut().enumerate() {
            *cell = (0..3).map(|k| axes[k][i] * by[k] * axes[k][j]).sum();
        }
    }
    Some(out)
}

/// The eigenvalues and eigenvectors (each one long) of a symmetric matrix,
/// by Jacobi's turns.
pub(crate) fn eigen(mut m: [Vec3; 3]) -> ([f64; 3], [Vec3; 3]) {
    let mut axes = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    for _ in 0..32 {
        let off = m[0][1].abs() + m[0][2].abs() + m[1][2].abs();
        let on = m[0][0].abs() + m[1][1].abs() + m[2][2].abs();
        if off.is_nan() || off <= 1e-15 * on {
            break;
        }
        for (p, q) in [(0, 1), (0, 2), (1, 2)] {
            if m[p][q] == 0.0 {
                continue;
            }
            let theta = (m[q][q] - m[p][p]) / (2.0 * m[p][q]);
            let t = theta.signum() / (theta.abs() + (theta * theta + 1.0).sqrt());
            let t = if theta == 0.0 { 1.0 } else { t };
            let c = 1.0 / (t * t + 1.0).sqrt();
            let s = t * c;
            for row in &mut m {
                let (a, b) = (row[p], row[q]);
                row[p] = c * a - s * b;
                row[q] = s * a + c * b;
            }
            let (a, b) = (m[p], m[q]);
            m[p] = std::array::from_fn(|k| c * a[k] - s * b[k]);
            m[q] = std::array::from_fn(|k| s * a[k] + c * b[k]);
            let (a, b) = (axes[p], axes[q]);
            axes[p] = std::array::from_fn(|k| c * a[k] - s * b[k]);
            axes[q] = std::array::from_fn(|k| s * a[k] + c * b[k]);
        }
    }
    ([m[0][0], m[1][1], m[2][2]], axes)
}
