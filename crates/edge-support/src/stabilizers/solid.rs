//! Stabilizers as solids, for a model that is to have them as geometry of its
//! own: a port of the reference's Support/StabilizerMesh.cpp. Every pillar,
//! brace and strut is one closed solid whose section at any height is what
//! [`slice`](super::slice) has there.
//!
//! The reference works out each strut's ends by a search along every one of
//! its sides. Here a strut is made longer than it is to be and cut by a
//! boolean with the room it may fill, which gives the same solid.

use std::f64::consts::{PI, SQRT_2};

use edge_mesh::Mesh;
use edge_mesh::boolean::{Op, boolean};

use super::{Brace, CIRCLE, Frame, Pillar, Plan, StabilizerSettings, Strut, strip, to_stretch};
use crate::SupportError;
use crate::beside::bake::{CAP, prism};
use crate::fins::{EPSILON, Layer, Vec2, dot, in_mm, length, less, plus, times};

type Loop = Vec<[f64; 3]>;

/// The solid through `loops`, corner to corner, closed at both ends
/// (`loft_loops`). They have as many corners each, and are convex.
fn loft(loops: &[Loop]) -> Mesh {
    let count = loops[0].len();
    let mut mesh = Mesh::default();
    let mut vertex = |at: [f64; 3]| {
        mesh.vertices.push(at.map(|c| c as f32));
        (mesh.vertices.len() - 1) as u32
    };
    let rings: Vec<Vec<u32>> = (loops.iter())
        .map(|ring| ring.iter().map(|at| vertex(*at)).collect())
        .collect();
    let mut middle = |ring: &Loop| {
        vertex([0, 1, 2].map(|axis| ring.iter().map(|at| at[axis]).sum::<f64>() / count as f64))
    };
    let ends = [middle(&loops[0]), middle(&loops[loops.len() - 1])];
    for pair in rings.windows(2) {
        for i in 0..count {
            let j = (i + 1) % count;
            mesh.triangles.push([pair[0][i], pair[0][j], pair[1][j]]);
            mesh.triangles.push([pair[0][i], pair[1][j], pair[1][i]]);
        }
    }
    let (first, last) = (&rings[0], &rings[rings.len() - 1]);
    for i in 0..count {
        let j = (i + 1) % count;
        mesh.triangles.push([ends[0], first[j], first[i]]);
        mesh.triangles.push([ends[1], last[i], last[j]]);
    }
    if mesh.signed_volume() < 0.0 {
        for triangle in &mut mesh.triangles {
            triangle.swap(1, 2);
        }
    }
    mesh
}

/// The corners of an ellipse at height `z`, as those of a layer are.
fn ellipse(middle: Vec2, way: Vec2, long: f64, wide: f64, z: f64) -> Loop {
    let across = [-way[1], way[0]];
    (0..CIRCLE)
        .map(|at| {
            let (sin, cos) = (2.0 * PI * at as f64 / CIRCLE as f64).sin_cos();
            let on = plus(middle, times(way, long * cos));
            let [x, y] = plus(on, times(across, wide * sin));
            [x, y, z]
        })
        .collect()
}

/// A pillar (`pillar_shell`): it widens evenly between the bed, the top of its
/// foot and its own top.
fn pillar(own: &Pillar, settings: &StabilizerSettings) -> Option<Mesh> {
    let top = own.top + CAP;
    if top <= EPSILON {
        // A strut that comes down to the bed by itself.
        return None;
    }
    let mut heights = vec![0.0];
    let foot = settings.foot(0.0);
    if foot > EPSILON && foot < top - EPSILON {
        heights.push(foot);
    }
    if settings.tapered() && own.top > heights[heights.len() - 1] + EPSILON {
        heights.push(own.top);
    }
    heights.push(top);
    let frame = Frame::new(own.at, own.way, settings);
    let loops: Vec<Loop> = (heights.into_iter())
        .map(|z| {
            let grown = settings.taper(z, own.top) + settings.foot(z);
            match own.column {
                true => (frame.corners(grown)).map(|[x, y]| [x, y, z]).collect(),
                false => {
                    let radius = settings.radius + grown;
                    ellipse(own.at, [1.0, 0.0], radius, radius, z)
                }
            }
        })
        .collect();
    Some(loft(&loops))
}

/// A brace (`brace_shell`): a round bar at 45 degrees cut upright at the
/// middles of its two pillars, which is that cut moved from the one to the
/// other.
fn brace(own: &Brace) -> Mesh {
    let way = own.way();
    let across = [-way[1], way[0]];
    let loops = [0.0, own.span()].map(|along| {
        (0..CIRCLE)
            .map(|at| {
                let (sin, cos) = (2.0 * PI * at as f64 / CIRCLE as f64).sin_cos();
                let aside = times(across, own.radius * sin);
                let [x, y] = plus(plus(own.from, times(way, along)), aside);
                [x, y, own.from_z + along - SQRT_2 * own.radius * cos]
            })
            .collect::<Loop>()
    });
    loft(&loops)
}

/// The way the part's wall faces at `strut`'s tip, or the strut's own where
/// the two are far apart: a cut along that wall would leave a sliver
/// (`StrutTube`).
fn wall(layers: &[Layer<'_>], strut: &Strut) -> Vec2 {
    let layer = (layers.iter())
        .find(|layer| layer.top + EPSILON >= strut.tip_z)
        .or(layers.last());
    let nearest = (layer.iter().flat_map(|layer| layer.islands))
        .flat_map(|island| {
            let points = &island.contour.points;
            (points.iter().zip(points.iter().cycle().skip(1))).map(|(a, b)| [in_mm(*a), in_mm(*b)])
        })
        .filter(|[a, b]| length(less(*b, *a)) > EPSILON)
        .map(|[a, b]| (to_stretch(strut.tip, a, b), less(b, a)))
        .min_by(|a, b| a.0.total_cmp(&b.0));
    let Some((_, edge)) = nearest else {
        return strut.way;
    };
    // An outline runs anticlockwise: outside is to its right.
    let out = times([edge[1], -edge[0]], 1.0 / length(edge));
    match dot(out, strut.way) > 0.5 {
        true => out,
        false => strut.way,
    }
}

/// A strut (`StrutTube`), none where nothing of it is left: cut off at the gap
/// before the part's wall, which faces `wall`, over its tip, at the middle of
/// its pillar and at the bed.
fn strut(
    own: &Strut,
    settings: &StabilizerSettings,
    wall: Vec2,
) -> Result<Option<Mesh>, SupportError> {
    let back = own.set_back(settings.gap);
    let tip = 0.5 * settings.tip;
    let more = SQRT_2 * tip.max(settings.radius) + settings.gap + 1.0;
    // From its tip on, `down` below it.
    let at = |down: f64, radius: f64| {
        let z = back.tip_z - down;
        ellipse(back.at(z), back.way, SQRT_2 * radius, radius, z)
    };
    let tube = loft(&[
        at(back.run + more, settings.radius),
        at(back.run, settings.radius),
        at(0.0, tip),
        at(-more, tip),
    ]);
    let size = 4.0 * (back.run + more);
    let behind = plus(own.tip, times(wall, settings.gap));
    let room = edge_clip::difference(
        &[strip(own.pillar(), times(own.way, -1.0), 2.0 * size, size)],
        &[strip(behind, times(wall, -1.0), 8.0 * size, 4.0 * size)],
    )?;
    let Some(room) = prism(&room, 0.0, back.tip_z + CAP) else {
        return Ok(None);
    };
    let cut = boolean(&tube, &room, Op::Intersection).ok();
    Ok(cut.filter(|mesh| !mesh.triangles.is_empty()))
}

/// Everything of `plan`, each by itself (`stabilizer_shells`).
pub(crate) fn shells(
    layers: &[Layer<'_>],
    settings: &StabilizerSettings,
    plan: &Plan,
) -> Result<Vec<Mesh>, SupportError> {
    let mut found: Vec<Mesh> = (plan.pillars.iter())
        .filter_map(|own| pillar(own, settings))
        .collect();
    found.extend(plan.braces.iter().map(brace));
    for own in &plan.struts {
        found.extend(strut(own, settings, wall(layers, own))?);
    }
    Ok(found)
}
