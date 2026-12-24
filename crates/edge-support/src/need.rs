//! Whether a part that is printed without supports needs them
//! (PrintObject.cpp `is_support_necessary`): parts of it that start in
//! mid-air, or that reach far out over nothing. Found as the older tree
//! styles find what to hold up (TreeSupport.cpp `detect_overhangs`, as far
//! as its `check_support_necessity` goes).

use edge_clip::Join;
use edge_geom::{ExPolygon, scaled};
use rayon::prelude::*;

use crate::SupportError;
use crate::tree::geometry::{Polys, diff, intersection_near, offset};
use crate::tree::overhangs::{extrudable, reaches_beyond, threshold};

/// Why a part needs supports, the graver first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Need {
    /// Something starts in mid-air.
    Floating,
    /// Something reaches more than [`FAR`] out from what holds it.
    Cantilever,
}

/// How far a part may reach out by itself, in mm.
const FAR: f64 = 6.0;
/// More overhangs than this on a layer and it is not looked at: a pattern,
/// that would take long. The reference looks at no layer it comes to after
/// that one, which goes by how its threads run.
const MANY: usize = 100;

/// Why a part cut into `slices` needs supports, if it does: `height_of`
/// tells how high each layer is, `width` is that of its lines, and `angle`
/// the steepest overhang that is held up (`support_threshold_angle`).
pub fn needed(
    slices: &[&[ExPolygon]],
    height_of: &(dyn Fn(usize) -> f64 + Sync),
    width: f64,
    angle: f64,
) -> Result<Option<Need>, SupportError> {
    // A layer like the one under it hangs over nothing: only where the
    // outline changes is there anything to look for.
    let changes: Vec<bool> = (0..slices.len())
        .into_par_iter()
        .map(|layer| layer > 0 && slices[layer] != slices[layer - 1])
        .collect();
    let printable: Vec<Polys> = (0..slices.len())
        .into_par_iter()
        .map(
            |layer| match changes[layer] || changes.get(layer + 1).copied().unwrap_or(false) {
                true => extrudable(slices[layer], scaled(width)),
                false => Ok(Vec::new()),
            },
        )
        .collect::<Result<_, _>>()?;
    let threshold = threshold(angle);
    let found: Vec<Option<Need>> = (1..slices.len())
        .into_par_iter()
        .filter(|layer| changes[*layer])
        .map(|layer| -> Result<Option<Need>, SupportError> {
            let (current, lower) = (&printable[layer], &printable[layer - 1]);
            let reach = height_of(layer - 1) / threshold.tan();
            let lower_grown = offset(lower, scaled(reach), Join::Square)?;
            let overhangs = diff(current, &lower_grown)?;
            if overhangs.len() > MANY {
                return Ok(None);
            }
            let lower_near = offset(lower, scaled(0.1 * width), Join::MITER)?;
            for slice in current {
                let one = std::slice::from_ref(slice);
                if intersection_near(one, &lower_near)?.is_empty()
                    && !offset(one, -scaled(0.1 * width), Join::MITER)?.is_empty()
                {
                    return Ok(Some(Need::Floating));
                }
            }
            // What is nowhere wider than this reaches nowhere so far.
            let far = scaled(FAR) as f64;
            let wide = |overhang: &&ExPolygon| {
                crate::tree::geometry::extent(std::slice::from_ref(overhang))
                    .is_some_and(|[a, b, c, d]| ((c - a) as f64).hypot((d - b) as f64) > far)
            };
            let mut overhangs = overhangs.iter().filter(wide).peekable();
            if overhangs.peek().is_none() {
                return Ok(None);
            }
            let held = offset(
                &lower_grown,
                scaled((width - reach).max(0.0) + 0.1),
                Join::MITER,
            )?;
            for overhang in overhangs {
                let edge = intersection_near(std::slice::from_ref(overhang), &held)?;
                if !edge.is_empty() && reaches_beyond(&overhang.contour.points, &edge, far) {
                    return Ok(Some(Need::Cantilever));
                }
            }
            Ok(None)
        })
        .collect::<Result<_, _>>()?;
    Ok(found.into_iter().flatten().min())
}

#[cfg(test)]
mod tests {
    use edge_geom::{Point2, Polygon};

    use super::*;

    fn block(x: [f64; 2], y: [f64; 2]) -> ExPolygon {
        let corner = Point2::from_mm;
        ExPolygon {
            contour: Polygon {
                points: vec![
                    corner(x[0], y[0]),
                    corner(x[1], y[0]),
                    corner(x[1], y[1]),
                    corner(x[0], y[1]),
                ],
            },
            holes: Vec::new(),
        }
    }

    /// Ten layers of a post 10 mm square, then ten of `above`.
    fn need(above: Vec<ExPolygon>) -> Option<Need> {
        let post = vec![block([0.0, 10.0], [0.0, 10.0])];
        let mut slices: Vec<&[ExPolygon]> = vec![&post; 10];
        slices.extend(vec![above.as_slice(); 10]);
        needed(&slices, &|_| 0.2, 0.42, 30.0).unwrap()
    }

    #[test]
    fn what_floats_or_reaches_far_needs_supports() {
        let post = || block([0.0, 10.0], [0.0, 10.0]);
        assert_eq!(need(vec![post()]), None);
        assert_eq!(need(vec![block([0.0, 14.0], [0.0, 10.0])]), None);
        let arm = block([0.0, 18.0], [0.0, 10.0]);
        assert_eq!(need(vec![arm.clone()]), Some(Need::Cantilever));
        // Something in mid-air beside it says more.
        let apart = block([30.0, 33.0], [0.0, 3.0]);
        assert_eq!(need(vec![arm, apart]), Some(Need::Floating));
        // Too thin to be printed at all.
        let hair = block([30.0, 30.2], [0.0, 3.0]);
        assert_eq!(need(vec![post(), hair]), None);
    }
}
