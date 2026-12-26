//! The round face a curved text stands on: found so that the text's arc
//! follows its edge from the start, and so that the arc can be put about
//! its middle (GLGizmoEmboss.cpp `detect_face_circle` and
//! `center_arc_on_object`, EmbossBend.cpp `fit_round_outline` and
//! `surface_round_area`). All of it in the text's own frame.

use edge_3mf::PartKind;
use edge_geom::{Point2, convex_hull, scaled, unscaled};
use edge_mesh::{Mesh, Transform, raycast::Tree};

use super::super::{Model, refused};
use crate::Failure;

type Flat = [f64; 2];

/// How near the text's plane a corner is to lie on the face under it, in
/// mm.
const ON_FACE_MM: f64 = 0.05;

/// The steepest a surface may be for text to be projected on it cleanly,
/// in degrees (`surface_round_area`'s `max_slope_deg`).
const STEEPEST_DEG: f64 = 45.0;

/// What a curved text stands on, in the plane of the text.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Ground {
    /// The middle of the face, or of the object seen along the text's Z.
    pub center: Option<Flat>,
    /// A round face's circle, or that much of a round object as is not too
    /// steep: its middle and radius.
    pub circle: Option<(Flat, f64)>,
}

fn away(a: Flat, b: Flat) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// The circle through the points of a rim by least squares; none for
/// fewer than twelve, one that is not round to a hundredth of its radius,
/// or only part of a circle (`fit_round_outline`).
fn fit(rim: &[Flat]) -> Option<(Flat, f64)> {
    if rim.len() < 12 {
        return None;
    }
    let count = rim.len() as f64;
    // About their mean, which leaves the terms with a single x or y out.
    let mean = [0, 1].map(|i| rim.iter().map(|p| p[i]).sum::<f64>() / count);
    let near = |p: &Flat| [p[0] - mean[0], p[1] - mean[1]];
    let (mut xx, mut xy, mut yy, mut xs, mut ys, mut squares) = (0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
    for [x, y] in rim.iter().map(near) {
        let square = x * x + y * y;
        xx += x * x;
        xy += x * y;
        yy += y * y;
        xs += x * square;
        ys += y * square;
        squares += square;
    }
    let den = 2.0 * (xx * yy - xy * xy);
    if den.abs() <= f64::EPSILON * xx * yy {
        return None;
    }
    let center = [(xs * yy - ys * xy) / den, (ys * xx - xs * xy) / den];
    let radius = (center[0].powi(2) + center[1].powi(2) + squares / count).sqrt();
    if !(radius.is_finite() && radius > 0.0) {
        return None;
    }
    let off: f64 = (rim.iter().map(near))
        .map(|p| (away(p, center) - radius).powi(2))
        .sum();
    if (off / count).sqrt() > 0.01 * radius {
        return None;
    }
    let mut angles: Vec<f64> = (rim.iter().map(near))
        .map(|p| (p[1] - center[1]).atan2(p[0] - center[0]))
        .collect();
    angles.sort_by(f64::total_cmp);
    let round = angles[0] + std::f64::consts::TAU - angles[angles.len() - 1];
    let gap = (angles.windows(2).map(|w| w[1] - w[0])).fold(round, f64::max);
    (gap <= std::f64::consts::FRAC_PI_4)
        .then_some(([mean[0] + center[0], mean[1] + center[1]], radius))
}

/// A round object seen along Z: its middle, its radius, and how far out it
/// is not steeper than [`STEEPEST_DEG`] (`surface_round_area`).
fn outline(points: &[[f64; 3]]) -> Option<(Flat, f64, f64)> {
    const BINS: usize = 64;
    if points.len() < 12 {
        return None;
    }
    let hull = convex_hull(points.iter().map(|p| Point2 {
        x: scaled(p[0]),
        y: scaled(p[1]),
    }));
    let rim: Vec<Flat> = (hull.points.iter())
        .map(|p| [unscaled(p.x), unscaled(p.y)])
        .collect();
    let (center, radius) = fit(&rim)?;
    // The highest point of each ring, and how far out it is.
    let mut top: Vec<Option<(f64, f64)>> = vec![None; BINS];
    for p in points {
        let out = away([p[0], p[1]], center);
        let bin = &mut top[((out / radius * BINS as f64) as usize).min(BINS - 1)];
        if bin.is_none_or(|(z, _)| p[2] > z) {
            *bin = Some((p[2], out));
        }
    }
    // Inwards from the edge to where it is flat enough, so that a knob in
    // the middle of a lid takes nothing off.
    let steepest = STEEPEST_DEG.to_radians().tan();
    let mut outer: Option<(f64, f64)> = None;
    let mut usable = None;
    for (z, out) in top.into_iter().rev().flatten() {
        let Some((z0, out0)) = outer else {
            outer = Some((z, out));
            continue;
        };
        let run = out0 - out;
        if run < radius * 1e-3 {
            continue;
        }
        if (z0 - z).abs() / run <= steepest {
            usable = Some(out0);
            break;
        }
        outer = Some((z, out));
    }
    // Steep everywhere: a cone's tip.
    let usable = usable.or(outer.map(|(_, out)| out)).unwrap_or(0.0);
    Some((center, radius, usable.clamp(0.0, radius)))
}

/// A box about points, its middle.
fn middle(points: impl Iterator<Item = Flat>) -> Option<Flat> {
    points
        .map(|p| (p, p))
        .reduce(|(low, high), (p, _)| {
            (
                [low[0].min(p[0]), low[1].min(p[1])],
                [high[0].max(p[0]), high[1].max(p[1])],
            )
        })
        .map(|(low, high)| [(low[0] + high[0]) / 2.0, (low[1] + high[1]) / 2.0])
}

/// A point on a face, and which way the face looks there.
pub type OnFace = ([f64; 3], [f64; 3]);

impl Model {
    /// The object's printed parts but `part` in the frame, other texts and
    /// drawings left out if `plain`.
    fn emboss_ground_mesh(
        &self,
        object: u64,
        part: Option<u64>,
        frame: &Transform,
        plain: bool,
    ) -> Result<Mesh, Failure> {
        let at = self.object_at(object)?;
        let shape = &self.objects[at].shape;
        let back = frame
            .inverse()
            .ok_or_else(|| refused("the text is squashed flat"))?;
        let mut mesh = Mesh::default();
        for (held, id) in shape.parts.iter().zip(&shape.ids) {
            if held.kind == PartKind::Normal
                && Some(*id) != part
                && !(plain && (held.text.is_some() || held.svg.is_some()))
            {
                mesh.append(&held.mesh, &held.transform.then(&back));
            }
        }
        Ok(mesh)
    }

    /// What the text `part` on `frame` stands on, `off` mm off it; with
    /// `on_surface` the object seen along the text's Z counts, not only the
    /// face under it.
    pub fn emboss_ground(
        &self,
        object: u64,
        part: Option<u64>,
        frame: &Transform,
        off: f64,
        on_surface: bool,
    ) -> Result<Ground, Failure> {
        let mesh = self.emboss_ground_mesh(object, part, frame, true)?;
        let points: Vec<[f64; 3]> = (mesh.vertices.iter()).map(|v| v.map(f64::from)).collect();
        let face: Vec<Flat> = (points.iter())
            .filter(|p| (p[2] + off).abs() <= ON_FACE_MM)
            .map(|p| [p[0], p[1]])
            .collect();
        let round = on_surface.then(|| outline(&points)).flatten();
        let on_face = middle(face.iter().copied());
        let center = match round {
            Some((center, _, _)) => Some(center),
            None => (on_face.filter(|_| !on_surface))
                .or_else(|| middle(points.iter().map(|p| [p[0], p[1]]))),
        };
        // A round flat face: its outer rim is a circle about its middle.
        let flat = on_face.and_then(|about| {
            let far = face.iter().map(|p| away(*p, about)).fold(0.0, f64::max);
            let rim: Vec<Flat> = (face.iter().copied())
                .filter(|p| away(*p, about) >= 0.85 * far)
                .collect();
            fit(&rim).filter(|(center, radius)| away(*center, about) <= 0.05 * radius)
        });
        let circle = match (flat, round) {
            // A flat face over most of the object wins; a few corners round
            // the top of a dome do not.
            (Some(flat), Some((_, radius, _))) if flat.1 >= 0.5 * radius => Some(flat),
            (_, Some((center, _, usable))) => Some((center, usable)),
            (flat, None) => flat,
        };
        Ok(Ground { center, circle })
    }

    /// Points of the text's plane set on the object along the text's Z, to
    /// the surface nearest the plane either way, each with the way out of
    /// the surface there; none where it meets none (`project_on_surface`).
    pub fn emboss_projected(
        &self,
        object: u64,
        part: Option<u64>,
        frame: &Transform,
        points: &[Flat],
    ) -> Result<Vec<Option<OnFace>>, Failure> {
        let tree = Tree::new(&self.emboss_ground_mesh(object, part, frame, false)?);
        Ok((points.iter())
            .map(|p| {
                let from = [p[0], p[1], 0.0];
                [-1.0, 1.0]
                    .into_iter()
                    .filter_map(|way| {
                        tree.hit(from, [0.0, 0.0, way], (0.0, f64::INFINITY), &|_| true)
                    })
                    .min_by(|a, b| a.point[2].abs().total_cmp(&b.point[2].abs()))
                    .map(|hit| (hit.point, tree.normal(hit.triangle)))
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ring(radius: f64, count: usize, z: f64) -> impl Iterator<Item = [f64; 3]> {
        (0..count).map(move |i| {
            let (sin, cos) = (std::f64::consts::TAU * i as f64 / count as f64).sin_cos();
            [radius * cos + 3.0, radius * sin - 7.0, z]
        })
    }

    #[test]
    fn a_whole_round_rim_is_found_and_nothing_else() {
        let rim: Vec<Flat> = ring(20.0, 36, 0.0).map(|p| [p[0], p[1]]).collect();
        let (center, radius) = fit(&rim).unwrap();
        assert!(away(center, [3.0, -7.0]) < 1e-9 && (radius - 20.0).abs() < 1e-9);
        // Half of one, too few points, and an oval.
        assert_eq!(fit(&rim[..18]), None);
        assert_eq!(fit(&rim[..11]), None);
        let oval: Vec<Flat> = rim.iter().map(|p| [p[0] * 1.1, p[1]]).collect();
        assert_eq!(fit(&oval), None);
    }

    #[test]
    fn a_dome_is_used_as_far_out_as_it_is_not_too_steep() {
        // Half a ball of 30 mm, a ring each degree.
        let points: Vec<[f64; 3]> = (0..=90)
            .flat_map(|deg| {
                let (sin, cos) = f64::from(deg).to_radians().sin_cos();
                ring(30.0 * sin, 72, 30.0 * cos - 30.0)
            })
            .collect();
        let (center, radius, usable) = outline(&points).unwrap();
        assert!(away(center, [3.0, -7.0]) < 1e-3 && (radius - 30.0).abs() < 1e-3);
        // As steep as 45 degrees at that angle from the top.
        let expected = 30.0 * STEEPEST_DEG.to_radians().sin();
        assert!((usable - expected).abs() < 1.0, "{usable} {expected}");
    }
}
