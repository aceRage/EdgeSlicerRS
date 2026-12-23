//! What the patterns that go by the whole of an object are laid from:
//! adaptive and support cubic from a tree of cubes, out of its mesh and the
//! solid fill that is to bridge its sparse fill (PrintObject.cpp
//! `prepare_adaptive_infill_data`), lightning from branches grown through
//! its layers (`prepare_lightning_infill_data`), and gyroid and its like
//! that grow sparser inwards from how deep its layers lie
//! (`prepare_adaptive_infill_fields`).

use std::sync::Arc;

use edge_geom::{ExPolygon, Point2, UNITS_PER_MM};
use edge_infill::{
    Frame, GradedFields, GradedMode, GradedObject, InfillSettings, Lightning, LightningHow,
    LightningObject, OctreeObject, OctreeSpacing, Octrees, Surface, WorthBridging,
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
        let of_it =
            |area: &ExPolygon| first(area).is_some_and(|point| frame_of(point).same_object(&frame));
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

/// How deep every point of an object is that some region of has its sparse
/// fill graded by it; None where none has. `heights` are the layers' own
/// and `tops` their tops over the plate, in mm.
pub(crate) fn grade(
    settings: &[&InfillSettings],
    objects: &[Frame],
    layers: &Layers<'_>,
    heights: &[f64],
    frame_of: &(dyn Fn(Point2) -> Frame + Sync),
) -> Option<Arc<GradedFields>> {
    // Full fill is not sparser anywhere.
    let mode = |own: &InfillSettings| {
        let open = (0.0..100.0).contains(&own.sparse_infill_density_percent);
        own.graded.filter(|_| open).map(|how| how.mode)
    };
    if settings.iter().all(|own| mode(own).is_none()) {
        return None;
    }
    let graded: Vec<GradedObject<'_>> = (objects.iter())
        .map(|&frame| {
            let of_it = |area: &ExPolygon| {
                (area.contour.points.first())
                    .is_some_and(|point| frame_of(*point).same_object(&frame))
            };
            let mut modes: Vec<GradedMode> = Vec::new();
            for (own, surfaces) in settings.iter().zip(layers.surfaces) {
                if let Some(mode) = mode(own)
                    && !modes.contains(&mode)
                    && (surfaces.iter().flatten()).any(|surface| of_it(&surface.area))
                {
                    modes.push(mode);
                }
            }
            // The tops by adding up the layers, as the reference has them:
            // a top that lies on the grid is in or out by the last digit.
            let foot = (layers.tops.first().zip(heights.first()))
                .map_or(0.0, |(top, height)| top - height);
            let slices = (layers.outlines.iter().zip(heights))
                .scan(0.0, |low, (islands, height)| {
                    let high = *low + height;
                    let (top, height) = (high + foot, high - *low);
                    *low = high;
                    let islands = islands.iter().filter(|area| of_it(area)).collect();
                    Some((top - height, top, islands))
                })
                .collect();
            GradedObject {
                frame,
                slices,
                modes,
            }
        })
        .collect();
    Some(Arc::new(GradedFields::of(&graded)))
}

/// The branches of the objects some region of which lays its sparse fill as
/// lightning, `hows` by region; None where none does. `surfaces` are the
/// regions', layer by layer, before their bridges are cut in.
pub(crate) fn branch(
    hows: &[Option<LightningHow>],
    objects: &[Frame],
    surfaces: &[Vec<Vec<Surface>>],
    worth: &WorthBridging,
    heights: &[f64],
    frame_of: &(dyn Fn(Point2) -> Frame + Sync),
) -> Result<Option<Arc<Lightning>>, Failure> {
    if hows.iter().all(Option::is_none) {
        return Ok(None);
    }
    let lightning: Vec<bool> = hows.iter().map(Option::is_some).collect();
    let mut grown = Vec::new();
    for &frame in objects {
        let of_it = |area: &ExPolygon| {
            (area.contour.points.first()).is_some_and(|point| frame_of(*point).same_object(&frame))
        };
        let mut own: Vec<LightningHow> = Vec::new();
        for (how, surfaces) in hows.iter().zip(surfaces) {
            if let Some(how) = how
                && !own.contains(how)
                && (surfaces.iter().flatten()).any(|surface| of_it(&surface.area))
            {
                own.push(*how);
            }
        }
        if !own.is_empty() {
            grown.push(LightningObject {
                frame,
                sparse: edge_infill::sparse_under_bridges(surfaces, &lightning, worth, &of_it)?,
                heights: heights.to_vec(),
                hows: own,
            });
        }
    }
    Ok(Some(Arc::new(Lightning::grow(&grown)?)))
}
