//! Flat shapes raised between two heights, and stacks of them united into
//! one closed mesh (OutlineObjects.cpp `outline_prism`,
//! `join_outline_bands`).

use edge_geom::{ExPolygon, Polygon, unscaled};
use edge_mesh::boolean::{Op, Solid};
use edge_mesh::primitives::{self, FlatRegion};
use edge_mesh::{Mesh, Transform};

use crate::OutlineError;

/// A shape between two heights in mm.
#[derive(Clone, Debug)]
pub struct Band {
    pub shape: Vec<ExPolygon>,
    pub from: f64,
    pub to: f64,
}

/// Rounds of mending a shape that touches or crosses itself.
const HEAL: u32 = 10;

/// The shape as a closed solid from `from` to `to`; empty for an empty one.
/// An island whose top cannot be cut into triangles (a sliver that runs
/// back along itself) is left out and the others kept.
pub fn prism(shape: &[ExPolygon], from: f64, to: f64) -> Result<Mesh, OutlineError> {
    if shape.is_empty() || to <= from {
        return Ok(Mesh::default());
    }
    let mut healed = shape.to_vec();
    edge_text::heal(&mut healed, HEAL)?;
    let regions: Vec<FlatRegion> = healed.iter().filter_map(flat).collect();
    let (from, to) = (from as f32, to as f32);
    if let Some(mesh) = primitives::prism(&regions, from, to) {
        return Ok(outward(mesh));
    }
    let mut mesh = Mesh::default();
    for region in regions {
        if let Some(island) = primitives::prism(&[region], from, to) {
            mesh.append(&outward(island), &Transform::IDENTITY);
        }
    }
    Ok(mesh)
}

/// The rings in mm as a mesh keeps them. Corners that fall on their
/// neighbour in single precision are one; what is left with no area goes.
fn flat(region: &ExPolygon) -> Option<FlatRegion> {
    let ring = |ring: &Polygon| -> Option<Vec<[f32; 2]>> {
        let mut points: Vec<[f32; 2]> = ring
            .points
            .iter()
            .map(|p| [unscaled(p.x) as f32, unscaled(p.y) as f32])
            .collect();
        points.dedup();
        while points.len() > 1 && points.first() == points.last() {
            points.pop();
        }
        (points.len() > 2).then_some(points)
    };
    Some((
        ring(&region.contour)?,
        region.holes.iter().filter_map(ring).collect(),
    ))
}

fn outward(mut mesh: Mesh) -> Mesh {
    if mesh.signed_volume() < 0.0 {
        for triangle in &mut mesh.triangles {
            triangle.swap(1, 2);
        }
    }
    mesh
}

/// The bands, standing on one another, as one mesh, and whether it is one:
/// where uniting them fails they are put side by side in it as they are,
/// each closed, which slices the same.
pub fn join(bands: &[Band]) -> Result<(Mesh, bool), OutlineError> {
    let mut prisms = Vec::with_capacity(bands.len());
    for band in bands {
        let mesh = prism(&band.shape, band.from, band.to)?;
        if !mesh.triangles.is_empty() {
            prisms.push(mesh);
        }
    }
    if prisms.len() < 2 {
        return Ok((prisms.pop().unwrap_or_default(), true));
    }
    if let Some(mesh) = united(&prisms) {
        return Ok((mesh, true));
    }
    let mut mesh = Mesh::default();
    for prism in &prisms {
        mesh.append(prism, &Transform::IDENTITY);
    }
    Ok((mesh, false))
}

fn united(prisms: &[Mesh]) -> Option<Mesh> {
    let mut all: Option<Solid> = None;
    for prism in prisms {
        let solid = Solid::new(prism).ok()?;
        all = Some(match all {
            Some(before) => before.boolean(&solid, Op::Union).ok()?,
            None => solid,
        });
    }
    let mesh = all?.mesh().ok()?;
    (!mesh.triangles.is_empty()).then_some(mesh)
}
