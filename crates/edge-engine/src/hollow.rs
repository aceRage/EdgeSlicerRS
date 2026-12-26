//! Parts printed as a closed shell of even thickness round an empty cavity
//! (`hollow_interior`, `hollow_shell_thickness`), as the reference makes
//! them (FDMHollowing.cpp `hollow_volume_slices`, called by
//! PrintObjectSlice.cpp `slice_volumes`): each hollowed part's cavity
//! ([`edge_mesh::hollow`]) is cut out of that part's own outlines, before
//! they are shared out among the regions, and so before modifiers, height
//! ranges, paint and the shells above and below. Its ceiling is bridged as
//! any other overhang is.
//!
//! Every printed part is hollowed by itself, by the settings of the lowest
//! region it has; one asked to be hollowed that is too thin is said, with
//! a shell that would have left room.

use std::sync::Arc;

use edge_3mf::{Body, Painted};
use edge_clip::{ClipError, Join};
use edge_config::Settings;
use edge_geom::{ExPolygon, scaled};
use edge_mesh::{SlicingMesh, hollow::CLOSING_DISTANCE};
use rayon::prelude::*;

use crate::Failure;

/// The thickness of the shell a part is to be printed as; none for a solid
/// one. `region` is the settings of the part's region, `object` its object
/// and `bottom` and `top` where it stands: over a part that spans several
/// height ranges the lowest one says it (`hollowing_config`).
fn shell(
    region: &Settings,
    object: Option<&crate::OwnObject>,
    (bottom, top): (f64, f64),
) -> Result<Option<f64>, Failure> {
    let lowest = object.and_then(|object| {
        (object.ranges.iter())
            .filter(|range| range.min_z < top && range.max_z > bottom)
            .min_by(|a, b| a.min_z.total_cmp(&b.min_z))
            // Over a gap below it the part's own settings come first.
            .filter(|range| range.min_z <= bottom + 1e-4)
    });
    let own = |key: &str| {
        (lowest?.settings.iter().rev())
            .find(|(set, _)| set == key)
            .map(|(_, value)| value.trim())
    };
    let on = match own("hollow_interior") {
        Some(on) => matches!(on, "1" | "true"),
        None => region.flag("hollow_interior")? == Some(true),
    };
    if !on {
        return Ok(None);
    }
    let thickness = match own("hollow_shell_thickness") {
        Some(own) => own
            .parse()
            .map_err(|_| format!("hollow_shell_thickness \"{own}\" is not a number"))?,
        None => region.float("hollow_shell_thickness")?.unwrap_or(3.0),
    };
    Ok(Some(thickness))
}

/// The bodies with their cavities, and what is said of them.
type Hollowed = (Vec<Body>, Vec<String>);

/// `bodies` with the cavity of each that is to be hollowed, where any is,
/// and what is said of those that could not be. `settings_of` gives a
/// body's region's settings, by its place.
pub(crate) fn hollow<'s>(
    bodies: &[Body],
    settings_of: impl Fn(usize) -> &'s Settings,
    own: &[crate::OwnObject],
    labels: &[crate::InstanceLabel],
    planes: &[f64],
    making: edge_slice::Making,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Result<Option<Hollowed>, Failure> {
    let shells = (bodies.iter().enumerate())
        .map(|(at, body)| {
            let Some((low, high)) = body.solid.bounds() else {
                return Ok(None);
            };
            let object = body.part.and_then(|(object, _)| own.get(object));
            shell(
                settings_of(at),
                object,
                (f64::from(low[2]), f64::from(high[2])),
            )
        })
        .collect::<Result<Vec<_>, Failure>>()?;
    if shells.iter().all(Option::is_none) {
        return Ok(None);
    }
    let mut bodies = bodies.to_vec();
    let mut notes: Vec<String> = Vec::new();
    // Copies of an object are cut alike, but for where they stand.
    let mut made: Vec<(usize, Option<edge_mesh::hollow::Cavity>)> = Vec::new();
    for at in 0..bodies.len() {
        let Some(thickness) = shells[at] else {
            continue;
        };
        let cut = match &bodies[at].cut {
            Some(cut) => cut.clone(),
            None => {
                let mut cut = SlicingMesh::at([0, 0]);
                cut.append(&bodies[at].solid, &edge_mesh::Transform::IDENTITY);
                cut
            }
        };
        let seen = made.iter().position(|(before, _)| {
            shells[*before] == Some(thickness)
                && (bodies[*before].cut.as_ref()).is_some_and(|other| {
                    other.exact == cut.exact && other.mesh.triangles == cut.mesh.triangles
                })
        });
        let seen = match seen {
            Some(seen) => seen,
            None => {
                let mesh = edge_mesh::Mesh {
                    vertices: (cut.exact.iter()).map(|p| p.map(|c| c as f32)).collect(),
                    triangles: cut.mesh.triangles.clone(),
                };
                let cavity = edge_mesh::hollow::cavity(&mesh, thickness, cancelled)
                    .map_err(|_| crate::Cancelled)?;
                made.push((at, cavity));
                made.len() - 1
            }
        };
        let body = &mut bodies[at];
        let name = || {
            let object = body.part.and_then(|(object, _)| own.get(object));
            // A bare model is the only one there is.
            let copy = labels.get(body.object.unwrap_or(0));
            let whole = (object.map(|object| object.name.as_str()))
                .or(copy.map(|copy| copy.name.as_str()))
                .unwrap_or_default();
            let printed = object.map_or(0, |object| {
                (object.volumes.iter())
                    .filter(|volume| volume.kind == edge_3mf::PartKind::Normal)
                    .count()
            });
            match (object.zip(body.part)).and_then(|(of, (_, part))| of.volumes.get(part)) {
                Some(part) if printed > 1 => format!("Part \"{}\" of \"{whole}\"", part.name),
                _ => format!("\"{whole}\""),
            }
        };
        let note = match &made[seen].1 {
            None => {
                let depth = depth(body, planes, making)?;
                Some(too_thin(&name(), thickness, depth))
            }
            Some(cavity) => {
                let mut cavity_cut = SlicingMesh::at(cut.shift);
                cavity_cut.append(&cavity.mesh, &edge_mesh::Transform::IDENTITY);
                let mut cut = cut;
                cut.cavity = Some(Arc::new(cavity_cut));
                body.cut = Some(cut);
                (cavity.hollowed < cavity.bodies).then(|| {
                    format!(
                        "{} was hollowed only partly: {} of its {} separate bodies are too \
                         thin for a {} mm shell and stay solid.",
                        name(),
                        cavity.bodies - cavity.hollowed,
                        cavity.bodies,
                        short(thickness)
                    )
                })
            }
        };
        if let Some(note) = note
            && !notes.contains(&note)
        {
            notes.push(note);
        }
    }
    Ok(Some((bodies, notes)))
}

/// Painted objects with their parts' cavities, from `bodies`, the same parts
/// hollowed: the outline colour is shared out over is cut from them.
pub(crate) fn carve(painted: &[Painted], bodies: &[Body]) -> Vec<Painted> {
    let mut painted = painted.to_vec();
    for object in &mut painted {
        let its = (bodies.iter())
            .filter(|body| body.object == object.object)
            .filter_map(|body| body.cut.as_ref());
        for hollowed in its.filter(|cut| cut.cavity.is_some()) {
            for cut in &mut object.part_cuts {
                if cut.exact == hollowed.exact && cut.shift == hollowed.shift {
                    cut.cavity.clone_from(&hollowed.cavity);
                }
            }
        }
    }
    painted
}

/// A number as the reference's messages give it: up to six digits, none
/// that say nothing.
fn short(value: f64) -> String {
    let rounded = (value * 1e4).round() / 1e4;
    format!("{rounded}")
}

/// What is said of a part too thin to hollow, `depth` deep at its deepest.
fn too_thin(name: &str, thickness: f64, depth: f64) -> String {
    let most = ((depth - CLOSING_DISTANCE - 0.3) * 10.0).floor() / 10.0;
    if most >= 0.5 {
        format!(
            "{name} was not hollowed: a {} mm shell leaves no room for a cavity inside it. A \
             shell of up to about {} mm would.",
            short(thickness),
            short(most)
        )
    } else {
        format!(
            "{name} was not hollowed: it is too thin to leave a cavity inside any shell (about \
             {} mm at its thickest, and hollowing needs more than 5 mm).",
            short((20.0 * depth).round() / 10.0)
        )
    }
}

/// How deep the inside of a part reaches (`hollowing_depth`), by its
/// outlines at `planes`.
fn depth(body: &Body, planes: &[f64], making: edge_slice::Making) -> Result<f64, Failure> {
    let slices: Vec<Vec<ExPolygon>> = edge_slice::slice_regions(
        &[edge_slice::Body {
            solid: &body.solid,
            negative: None,
            filament: 1,
            cut: body.cut.as_ref().map(|cut| (cut, None)),
        }],
        planes,
        making,
    )?
    .into_iter()
    .map(|layer| layer.regions)
    .collect();
    Ok(deepest(&slices, planes)?)
}

/// The largest r such that a point of the part is r or more from its
/// surface, measured with a cylinder of that radius and twice that height:
/// a little less than the ball that fits.
fn deepest(slices: &[Vec<ExPolygon>], planes: &[f64]) -> Result<f64, ClipError> {
    let count = slices.len().min(planes.len());
    if count == 0 {
        return Ok(0.0);
    }
    // The planes are half a layer inside the part's bottom and top.
    let (bottom, top) = if count > 1 {
        (
            1.5 * planes[0] - 0.5 * planes[1],
            1.5 * planes[count - 1] - 0.5 * planes[count - 2],
        )
    } else {
        (planes[0], planes[0])
    };
    // No deeper than half its height, and half the narrower side of its
    // widest layer.
    let narrowest = |regions: &[ExPolygon]| {
        let points = || regions.iter().flat_map(|region| &region.contour.points);
        let side = |of: &dyn Fn(&edge_geom::Point2) -> i64| {
            let (low, high) = points().fold((i64::MAX, i64::MIN), |(low, high), p| {
                (low.min(of(p)), high.max(of(p)))
            });
            if high > low {
                edge_geom::unscaled(high - low)
            } else {
                0.0
            }
        };
        0.5 * side(&|p| p.x).min(side(&|p| p.y))
    };
    let across = (slices.iter())
        .map(|regions| narrowest(regions))
        .fold(0.0, f64::max);
    let mut high = (0.5 * (top - bottom)).min(across);
    let fits = |r: f64| -> Result<bool, ClipError> {
        let shrunk = (slices[..count].par_iter())
            .map(|regions| edge_clip::offset(regions, -scaled(r), Join::MITER))
            .collect::<Result<Vec<_>, _>>()?;
        for at in 0..count {
            if shrunk[at].is_empty() || planes[at] - r < bottom || planes[at] + r > top {
                continue;
            }
            // This layer the middle of the stack, all within r below and
            // above it with it.
            let mut left = shrunk[at].clone();
            let below = (0..at).rev().take_while(|&j| planes[j] >= planes[at] - r);
            let above = (at + 1..count).take_while(|&j| planes[j] <= planes[at] + r);
            for j in below.chain(above) {
                if left.is_empty() {
                    break;
                }
                left = edge_clip::intersection(&left, &shrunk[j])?;
            }
            if !left.is_empty() {
                return Ok(true);
            }
        }
        Ok(false)
    };
    let mut low = 0.0;
    for _ in 0..12 {
        if high - low <= 0.02 {
            break;
        }
        let middle = 0.5 * (low + high);
        if fits(middle)? {
            low = middle;
        } else {
            high = middle;
        }
    }
    Ok(low)
}

#[cfg(test)]
mod tests;
