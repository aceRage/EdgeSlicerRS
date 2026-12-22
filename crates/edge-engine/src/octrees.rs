//! What adaptive and support cubic are laid from: a tree of cubes for each
//! object, out of its mesh and the solid fill that is to bridge its sparse
//! fill (PrintObject.cpp `prepare_adaptive_infill_data`).

use std::sync::Arc;

use edge_geom::{ExPolygon, Point2, UNITS_PER_MM};
use edge_infill::{
    Frame, InfillSettings, OctreeObject, OctreeSpacing, Octrees, Surface, WorthBridging,
};
use edge_mesh::Mesh;

use crate::Failure;

/// The layers of a group of objects, as they are being filled.
pub(crate) struct Layers<'a> {
    /// Each region's surfaces, layer by layer.
    pub surfaces: &'a [Vec<Vec<Surface>>],
    /// What of them is to be laid as a bridge over sparse fill.
    pub worth: &'a WorthBridging,
    pub outlines: &'a [&'a [ExPolygon]],
    /// The top of each layer over the objects' foot, in mm.
    pub tops: &'a [f64],
    /// Where the objects' foot is, in mm.
    pub floor: f64,
}

/// The trees of the objects some region of which has such a pattern; None
/// where none has. `settings` are the regions', `objects` the meshes with
/// the frame each is laid about.
pub(crate) fn plant(
    settings: &[&InfillSettings],
    objects: &[(Frame, &Mesh)],
    layers: &Layers<'_>,
    frame_of: &(dyn Fn(Point2) -> Frame + Sync),
) -> Result<Option<Arc<Octrees>>, Failure> {
    if settings.iter().all(|own| own.octree_spacing().is_none()) {
        return Ok(None);
    }
    let first = |area: &ExPolygon| area.contour.points.first().copied();
    let mut planted = Vec::new();
    for &(frame, mesh) in objects {
        let of_it = |area: &ExPolygon| first(area).is_some_and(|point| frame_of(point) == frame);
        let mut spacings: Vec<OctreeSpacing> = Vec::new();
        for (own, surfaces) in settings.iter().zip(layers.surfaces) {
            if let Some(spacing) = own.octree_spacing()
                && !spacings.contains(&spacing)
                && (surfaces.iter().flatten()).any(|surface| of_it(&surface.area))
            {
                spacings.push(spacing);
            }
        }
        if spacings.is_empty() {
            continue;
        }
        let middle = [
            frame.origin.x as f64 / UNITS_PER_MM,
            frame.origin.y as f64 / UNITS_PER_MM,
        ];
        let pieces = edge_mesh::split::pieces(mesh)
            .iter()
            .map(|piece| {
                (piece.triangles.iter())
                    .map(|corners| {
                        corners.map(|v| {
                            let [x, y, z] = piece.vertices[v as usize].map(f64::from);
                            [x - middle[0], y - middle[1], z - layers.floor]
                        })
                    })
                    .collect()
            })
            .collect();
        let spanned = (layers.worth.surfaces(layers.surfaces))
            .filter(|(layer, _, area)| *layer > 0 && of_it(area))
            .map(|(layer, _, area)| {
                let ring = |points: &[Point2]| -> Vec<[f64; 2]> {
                    points
                        .iter()
                        .map(|p| {
                            [
                                (p.x - frame.origin.x) as f64 / UNITS_PER_MM,
                                (p.y - frame.origin.y) as f64 / UNITS_PER_MM,
                            ]
                        })
                        .collect()
                };
                let holes: Vec<_> = area.holes.iter().map(|hole| ring(&hole.points)).collect();
                let flat =
                    edge_mesh::primitives::flat_triangles(&ring(&area.contour.points), &holes)
                        .ok_or(
                            "a bridge over adaptive cubic infill could not be cut into triangles",
                        )?;
                let z = layers.tops[layer - 1];
                let triangles = flat
                    .iter()
                    .map(|corners| corners.map(|[x, y]| [x, y, z]))
                    .collect();
                Ok((layer, area.contour.points[0], triangles))
            })
            .collect::<Result<_, Failure>>()?;
        planted.push(OctreeObject {
            frame,
            pieces,
            spanned,
            spacings,
        });
    }
    Ok(Some(Arc::new(Octrees::build(
        &planted,
        layers.outlines,
        layers.tops,
        &|point| Some(frame_of(point)),
    )?)))
}
