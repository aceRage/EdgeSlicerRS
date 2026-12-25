//! Where on an image a point of a surface lies (`project_cylindrical`,
//! `project_spherical`, `box_plane_*` and `apply_uv_transform`).
//!
//! Everything is in millimetres until the last step. `v` runs down the
//! image, so the top of an image comes to the top of the model.

use crate::Vec3;
use edge_mesh::Transform;

use crate::layer::{Layer, Projection};
use crate::vec3::{cross, dot, length, sub, unit};

/// What a cylinder or a sphere is laid about: the middle of what is
/// painted and the axis that fits it (`texture_displacement_patch_frame`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub centre: Vec3,
    pub axis: Vec3,
}

impl Frame {
    /// About the corners of the painted triangles, each once for every
    /// triangle it is of; the axis is the one of the scene's that the
    /// mean of their normals leans on least.
    pub fn of(corners: impl IntoIterator<Item = (Vec3, Option<Vec3>)>) -> Self {
        let (mut centre, mut normal, mut count) = ([0.0; 3], [0.0; 3], 0.0);
        for (at, out) in corners {
            for k in 0..3 {
                centre[k] += at[k];
                normal[k] += out.map_or(0.0, |out| out[k]);
            }
            count += 1.0;
        }
        if count == 0.0 {
            return Self {
                centre,
                axis: [0.0, 0.0, 1.0],
            };
        }
        let lean = unit(normal).unwrap_or([0.0, 0.0, 1.0]).map(f64::abs);
        let least = match () {
            _ if lean[0] <= lean[1] && lean[0] <= lean[2] => 0,
            _ if lean[1] <= lean[2] => 1,
            _ => 2,
        };
        Self {
            centre: centre.map(|c| c / count),
            axis: std::array::from_fn(|k| f64::from(u8::from(k == least))),
        }
    }
}

impl Projection {
    /// The same for places that are as the part is `turned` in the scene
    /// (`back` undoes it), which is how it is baked. The reference takes a
    /// view's ways and a frame's rows for those of such places as they are,
    /// so that on a part that is turned the image comes from another side
    /// than it was seen from.
    pub(crate) fn turned(&self, turned: &Transform, back: &Transform) -> Self {
        match self {
            Self::View { right, up } => {
                let way = |of: Vec3, or: Vec3| unit(turned.apply(of)).unwrap_or(or);
                Self::View {
                    right: way(*right, [1.0, 0.0, 0.0]),
                    up: way(*up, [0.0, 1.0, 0.0]),
                }
            }
            // The rows times what takes such a place to the part's own.
            Self::Window(rows) => Self::Window(rows.map(|row| {
                let own = [row[0], row[1], row[2]];
                let along = |k: usize| dot(own, back.rows[k]);
                [along(0), along(1), along(2), along(3) + row[3]]
            })),
            same => same.clone(),
        }
    }
}

/// Where a point is in a projection frame; none for one that is not before
/// the eye (`project_uv_projective`).
fn through(rows: &[[f64; 4]; 3], at: Vec3) -> Option<[f64; 2]> {
    let [u, v, w] = rows.map(|row| dot([row[0], row[1], row[2]], at) + row[3]);
    (w > 1e-6).then(|| [u / w, v / w])
}

fn side(of: f64) -> f64 {
    if of >= 0.0 { 1.0 } else { -1.0 }
}

/// The three planes of a box round the model, each seen from outside: the
/// point on it and how much of the point's height it gives, by the fourth
/// power of the normal, so that no seam shows where another plane takes over.
fn box_planes(at: Vec3, normal: Vec3) -> [([f64; 2], f64); 3] {
    let share = normal.map(|c| (c * c) * (c * c));
    let sum: f64 = share.iter().sum();
    let share = match sum < 1e-8 {
        true => [0.0, 0.0, 1.0],
        false => share.map(|c| c / sum),
    };
    [
        ([side(normal[0]) * at[1], -at[2]], share[0]),
        ([-side(normal[1]) * at[0], -at[2]], share[1]),
        ([side(normal[2]) * at[0], -at[1]], share[2]),
    ]
}

/// Round an axis: the way round at the point's own distance, and along it.
fn round(at: Vec3, frame: &Frame) -> [f64; 2] {
    let up = unit(frame.axis).unwrap_or([0.0, 0.0, 1.0]);
    let other = match up[2].abs() < 0.9 {
        true => [0.0, 0.0, 1.0],
        false => [1.0, 0.0, 0.0],
    };
    let right = unit(cross(up, other)).unwrap_or([1.0, 0.0, 0.0]);
    let ahead = cross(up, right);
    let from = sub(at, frame.centre);
    let (x, y) = (dot(from, right), dot(from, ahead));
    [y.atan2(x) * x.hypot(y), -dot(from, up)]
}

/// Longitude and latitude, at the point's own distance.
fn globe(at: Vec3, frame: &Frame) -> [f64; 2] {
    let from = sub(at, frame.centre);
    let far = length(from);
    if far < 1e-8 {
        return [0.0; 2];
    }
    let [x, y, z] = from.map(|c| c / far);
    [y.atan2(x) * far, -z.clamp(-1.0, 1.0).asin() * far]
}

/// The places on the image a point takes its height from, in tiles (one
/// tile is 0 to 1), and the share of each.
pub(crate) fn places(
    layer: &Layer,
    aspect: f64,
    at: Vec3,
    normal: Vec3,
    frame: &Frame,
) -> [([f64; 2], f64); 3] {
    let none = ([0.0; 2], 0.0);
    let planes = match &layer.projection {
        Projection::Box => box_planes(at, normal),
        Projection::Cylinder => [(round(at, frame), 1.0), none, none],
        Projection::Sphere => [(globe(at, frame), 1.0), none, none],
        Projection::View { right, up } => [([dot(at, *right), -dot(at, *up)], 1.0), none, none],
        Projection::Unwrapped(sheet) => match sheet {
            None => box_planes(at, normal),
            Some(sheet) => match sheet.place(at) {
                Some(place) => [(place, 1.0), none, none],
                None => return [none; 3],
            },
        },
        Projection::Window(rows) => {
            return match through(rows, at) {
                Some(place) => [(place, 1.0), none, none],
                None => [none; 3],
            };
        }
    };
    let size = match layer.tile_mm <= 1e-6 {
        true => 1.0,
        false => 1.0 / layer.tile_mm,
    };
    let (sin, cos) = layer.turn_deg.to_radians().sin_cos();
    planes.map(|(on, share)| {
        let [u, v] = on.map(|c| c * size);
        // The tile is as high as the image's shape makes it, applied after
        // the turn: before it, the turn would skew the image.
        let turned = [u * cos - v * sin, (u * sin + v * cos) * aspect];
        (
            [turned[0] + layer.offset[0], turned[1] + layer.offset[1]],
            share,
        )
    })
}
