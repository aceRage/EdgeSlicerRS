//! Images laid onto a model's surface as relief: "Texture displacement"
//! (libslic3r/TextureDisplacement.cpp and libslic3r/TextureBake, whose
//! second pipeline, the one it uses unless told otherwise, this is).
//!
//! It is baked: the surface is cut finely where an image lies on it, each
//! corner is moved out by how bright the image is there, and what came out
//! flat is thinned again. The slicer is given the mesh that makes and
//! knows nothing of images.

mod fine;
mod image;
mod layer;
mod project;
mod thin;
pub mod unwrap;
mod vec3;

use std::collections::HashMap;

use edge_mesh::{Mesh, Transform};
use edge_visibility::Painted;
use rayon::prelude::*;

pub use image::{Image, MOST_POINTS};
pub use layer::{Blend, LAYERS, Layer, Projection, Tiling};
pub use vec3::Vec3;

use fine::Fine;
use project::Frame;

/// How near a place must be to what is painted to be on it, in mm.
const ON: f64 = 0.05;

/// A layer with its image and where it is painted: pieces of the mesh's
/// triangles, in the mesh's own coordinates.
pub struct Laid<'a> {
    pub layer: &'a Layer,
    pub image: &'a Image,
    /// Each piece and which of the mesh's triangles it is of.
    pub on: Vec<([[f32; 3]; 3], u32)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fineness {
    /// The longest edge of what carries an image, in mm; none for what
    /// suits the part's size ([`edge_for`]).
    pub edge: Option<f64>,
    /// How many triangles it may come to.
    pub triangles: usize,
}

impl Default for Fineness {
    fn default() -> Self {
        Self {
            edge: None,
            triangles: 750_000,
        }
    }
}

pub struct Baked {
    pub mesh: Mesh,
    /// For each triangle the one of the mesh before that it is, where it
    /// is still that one.
    pub same: Vec<Option<u32>>,
    /// The mark each triangle was given.
    pub marks: Vec<u32>,
    /// How many triangles that carry an image there would be, when they
    /// were kept to fewer than it takes.
    pub limited: Option<usize>,
}

/// It was called off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cancelled;

/// The edge a part is cut to when none is given: a 250th of its diagonal
/// (`recommend_v2_resolution`).
pub fn edge_for(mesh: &Mesh, placed: &Transform) -> f64 {
    let (mut low, mut high) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for v in &mesh.vertices {
        let at = placed.apply(v.map(f64::from));
        for k in 0..3 {
            (low[k], high[k]) = (low[k].min(at[k]), high[k].max(at[k]));
        }
    }
    let diagonal = vec3::length(vec3::sub(high, low));
    match diagonal.is_finite() {
        true => ((diagonal / 250.0).clamp(0.05, 5.0) * 100.0).ceil() / 100.0,
        false => 0.05,
    }
}

/// `build_texture_displacement`: the mesh with its layers baked in, none
/// when there is nothing to bake. `placed` is how it stands in the world:
/// images are as large as they are said to be there, and the sides they
/// are seen from are the world's; it is not where, so that a part takes
/// its images along.
///
/// `mark` tells, for a place on one of the mesh's triangles, what else is
/// painted there: triangles are not made to lie across a line between two
/// marks. `far` is told how far it is, 0 to 1.
pub fn bake(
    mesh: &Mesh,
    placed: &Transform,
    layers: &[Laid],
    mark: &(dyn Fn([f64; 3], u32) -> u32 + Sync),
    fineness: &Fineness,
    far: &(dyn Fn(f64) + Sync),
    stop: &(dyn Fn() -> bool + Sync),
) -> Result<Option<Baked>, Cancelled> {
    let going = |done: f64| {
        far(done);
        if stop() { Err(Cancelled) } else { Ok(()) }
    };
    let mut turned = *placed;
    turned.rows[3] = [0.0; 3];
    let Some(back) = turned.inverse() else {
        return Ok(None);
    };
    let mirrored = turned.is_mirrored();
    let world = |p: [f32; 3]| turned.apply(p.map(f64::from));

    // One corner for each place, to a hundred-thousandth of a millimetre
    // (`WELD_GRID_GEOMETRY`): a mesh may have its corners more than once,
    // or not quite meet where a circle was closed, and would come apart
    // there.
    let mut found: HashMap<[i64; 3], u32> = HashMap::new();
    let mut corners: Vec<[f32; 3]> = Vec::new();
    let one: Vec<u32> = (mesh.vertices.iter())
        .map(|v| {
            *found
                .entry(v.map(|c| (f64::from(c) * 1e5 + 0.5).floor() as i64))
                .or_insert_with(|| {
                    corners.push(*v);
                    corners.len() as u32 - 1
                })
        })
        .collect();
    let mut moves = vec![false; mesh.triangles.len()];
    let mut laid = Vec::new();
    for Laid { layer, image, on } in layers {
        if on.is_empty() || layer.depth_mm == 0.0 || layer.tile_mm <= 0.0 {
            continue;
        }
        for (_, of) in on {
            if let Some(moves) = moves.get_mut(*of as usize) {
                *moves = true;
            }
        }
        let pieces: Vec<[Vec3; 3]> = on.iter().map(|(piece, _)| piece.map(world)).collect();
        let frame = Frame::of(pieces.iter().flat_map(|piece| {
            let normal = vec3::unit(vec3::across(*piece));
            let normal = normal.map(|n| n.map(|c| if mirrored { -c } else { c }));
            piece.map(|corner| (corner, normal))
        }));
        // The tree's corners are single precision, so are its answers.
        let region = Painted::new(
            pieces
                .iter()
                .map(|piece| piece.map(|p| p.map(|c| c as f32))),
        );
        let area: f64 = pieces.iter().map(|p| vec3::length(vec3::across(*p))).sum();
        let layer = Layer {
            projection: layer.projection.turned(&turned, &back),
            ..(*layer).clone()
        };
        let image = image.smoothed(layer.smoothing);
        laid.push((layer, image, frame, region, area));
    }
    if laid.is_empty() {
        return Ok(None);
    }
    going(0.02)?;

    let near = |at: Vec3, by: f64| {
        let at = at.map(|c| c as f32);
        (laid.iter()).any(|(_, _, _, region, _)| {
            (region.as_ref()).is_some_and(|region| region.within(at, by as f32))
        })
    };
    let height = |at: Vec3, normal: Vec3| {
        let place = at.map(|c| c as f32);
        let mut sum = None;
        for (layer, image, frame, region, _) in &laid {
            if !(region.as_ref()).is_some_and(|region| region.within(place, ON as f32)) {
                continue;
            }
            let height = layer.height(image, at, normal, frame);
            // The first there has nothing under it to go with.
            sum = Some(match sum {
                None => height,
                Some(under) => layer::blend(under, height, layer.blend),
            });
        }
        sum.unwrap_or(0.0)
    };

    let mut fine = Fine {
        at: corners.iter().map(|v| world(*v)).collect(),
        triangles: Vec::new(),
        of: Vec::new(),
        moves: Vec::new(),
    };
    let area =
        |t: &[u32; 3]| vec3::length(vec3::across(t.map(|v| world(mesh.vertices[v as usize]))));
    for (t, triangle) in mesh.triangles.iter().enumerate() {
        let [a, b, c] = triangle.map(|v| one[v as usize]);
        if a == b || b == c || c == a {
            continue;
        }
        fine.triangles
            .push(if mirrored { [a, c, b] } else { [a, b, c] });
        fine.of.push(t as u32);
        fine.moves.push(moves[t]);
    }
    let foot = fine.at.iter().map(|at| at[2]).fold(f64::INFINITY, f64::min);

    let edge = match fineness.edge {
        Some(edge) => edge.max(0.01),
        None => edge_for(mesh, placed),
    };
    let all = moves.iter().all(|moves| *moves);
    // Painted in part: a triangle's paint may end within it.
    let whole: f64 = (mesh.triangles.iter().zip(&moves))
        .filter(|(_, moves)| **moves)
        .map(|(t, _)| area(t))
        .sum();
    let sum: f64 = laid.iter().map(|(.., area)| area).sum();
    let in_part = sum < whole * (1.0 - 1e-4);
    let graded = (in_part || !all).then_some(&near as &fine::Near);
    let enough = fine.refine(edge, graded);
    going(0.3)?;
    if in_part || laid.len() > 1 {
        fine.keep_painted(&|at| near(at, ON));
        going(0.4)?;
    }
    fine.follow(&height);
    going(0.6)?;
    let mut marks: Vec<u32> = (fine.triangles.par_iter().zip(&fine.of))
        .map(|(triangle, of)| {
            let [a, b, c] = triangle.map(|v| fine.at[v as usize]);
            let middle = vec3::add(vec3::add(a, b), c).map(|c| c / 3.0);
            mark(back.apply(middle), *of)
        })
        .collect();
    fine.displace(&height);
    going(0.8)?;
    fine.stand(foot, 0.1);
    let moving = fine.moves.iter().filter(|moves| **moves).count();
    let slack = (edge / 32.0).clamp(0.005, 0.05);
    let takes = fine.thin(&mut marks, slack, fineness.triangles, stop)?;
    going(1.0)?;

    // Back to the mesh's own coordinates; what has not moved is not
    // worked out again, so that it is what it was to the last bit.
    let mut out = Mesh::default();
    let mut place: HashMap<u32, u32> = HashMap::new();
    let mut same = Vec::with_capacity(fine.triangles.len());
    let mut kept = Vec::with_capacity(fine.triangles.len());
    for (t, triangle) in fine.triangles.iter().enumerate() {
        let ids = triangle.map(|v| {
            *place.entry(v).or_insert_with(|| {
                let at = fine.at[v as usize];
                let still = (corners.get(v as usize)).filter(|own| world(**own) == at);
                out.vertices.push(match still {
                    Some(own) => *own,
                    None => back.apply(at).map(|c| c as f32),
                });
                out.vertices.len() as u32 - 1
            })
        });
        let [a, b, c] = ids.map(|v| out.vertices[v as usize]);
        // Corners less apart than single precision tells.
        if a == b || b == c || c == a {
            continue;
        }
        let [x, y, z] = ids;
        out.triangles
            .push(if mirrored { [x, z, y] } else { [x, y, z] });
        let of = fine.of[t];
        let now = out.triangle(out.triangles.len() - 1);
        same.push((now == mesh.triangle(of as usize)).then_some(of));
        kept.push(marks[t]);
    }
    Ok(Some(Baked {
        mesh: out,
        same,
        marks: kept,
        limited: match (enough, takes > fineness.triangles) {
            (true, true) => Some(takes),
            (true, false) => None,
            (false, _) => Some(moving),
        },
    }))
}

#[cfg(test)]
mod tests;
