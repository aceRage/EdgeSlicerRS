//! What hangs over on each layer, as triangles to be looked at over the
//! print: the reference's Preview overlays "Supported overhangs" and
//! "Unsupported overhangs" (SupportOverhangHighlight.cpp
//! `support_overhang_overlay`, GCodeViewer.cpp
//! `load_support_overhang_overlay`).

use edge_geom::{ExPolygon, Polygon, unscaled};
use rayon::prelude::*;

use crate::{Feature, MoveKind, Sliced, Toolpath};

/// Triangles in the layers of a toolpath, in the order of the layers.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Overlay {
    /// Where the corners of each layer start in `corners`, and at the end
    /// how many there are.
    pub starts: Vec<u32>,
    /// Three to a triangle, in mm on the plate.
    pub corners: Vec<[f32; 3]>,
}

/// What hangs over, on the layers of the toolpath it was made for.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Overhangs {
    /// What supports hold up.
    pub held: Overlay,
    /// What nothing does.
    pub loose: Overlay,
}

/// How far over a layer's lines the areas are, in mm: not hidden by them.
const OVER: f32 = 0.01;

/// Where the layers of a toolpath are.
#[derive(Clone, Debug, Default)]
pub struct Places(Vec<Place>);

#[derive(Clone, Debug)]
struct Place {
    /// Its top as the file names it.
    z: f32,
    /// The top of what is laid on it, which the printer's Z offset moves.
    top: f32,
    /// What its walls, surfaces and fill reach to: least and greatest.
    reach: [[f32; 2]; 2],
}

impl Place {
    /// How far a point is out of what the layer reaches to.
    fn away(&self, [x, y]: [f32; 2]) -> f32 {
        let [low, high] = self.reach;
        let out = |at: f32, low: f32, high: f32| (low - at).max(at - high).max(0.0);
        out(x, low[0], high[0]).max(out(y, low[1], high[1]))
    }
}

impl Toolpath {
    /// Where its layers are, for [`Sliced::overhangs`].
    pub fn places(&self) -> Places {
        places(self)
    }
}

fn places(path: &Toolpath) -> Places {
    let mut places: Vec<Place> = (path.layers.iter())
        .map(|layer| Place {
            z: layer.z,
            top: f32::NEG_INFINITY,
            reach: [[f32::INFINITY; 2], [f32::NEG_INFINITY; 2]],
        })
        .collect();
    for (at, step) in path.moves.iter().enumerate() {
        let of_a_part = !matches!(
            step.feature,
            Feature::None
                | Feature::Custom
                | Feature::Skirt
                | Feature::Brim
                | Feature::PrimeTower
                | Feature::Support
                | Feature::SupportInterface
                | Feature::SupportTransition
        );
        if step.kind != MoveKind::Extrude || !of_a_part {
            continue;
        }
        let Some(place) = places.get_mut(step.layer as usize) else {
            continue;
        };
        place.top = place.top.max(step.to[2]);
        for point in [path.moves[at.saturating_sub(1)].to, step.to] {
            for axis in 0..2 {
                place.reach[0][axis] = place.reach[0][axis].min(point[axis]);
                place.reach[1][axis] = place.reach[1][axis].max(point[axis]);
            }
        }
    }
    Places(places)
}

/// The triangles of an area, three corners each, in mm.
fn triangles(area: &ExPolygon) -> Vec<[f32; 2]> {
    let ring = |ring: &Polygon| -> Vec<[f64; 2]> {
        (ring.points.iter())
            .map(|point| [unscaled(point.x), unscaled(point.y)])
            .collect()
    };
    let holes: Vec<Vec<[f64; 2]>> = area.holes.iter().map(ring).collect();
    (edge_mesh::filled(&ring(&area.contour), &holes).into_iter())
        .flatten()
        .map(|corner| corner.map(|at| at as f32))
        .collect()
}

impl Sliced {
    /// What hangs over ([`Sliced::hanging`]) as triangles just over the
    /// lines of the layers of this print's toolpath, whose `places` are given.
    /// A layer is found by its height; where several have the same, as object
    /// by object, it is the one that lays its lines there.
    pub fn overhangs(&self, places: &Places) -> Overhangs {
        let places = &places.0;
        // The layers of the toolpath from the lowest up.
        let mut order: Vec<usize> = (0..places.len()).collect();
        order.sort_by(|a, b| places[*a].z.total_cmp(&places[*b].z).then(a.cmp(b)));
        let layer_of = |top: f32, points: &[[f32; 2]]| -> Option<usize> {
            let off = |at: usize| (places[at].z - top).abs();
            let above = order.partition_point(|at| places[*at].z < top);
            let nearest = [above.checked_sub(1), Some(above)]
                .into_iter()
                .flatten()
                .filter_map(|at| order.get(at))
                .map(|at| off(*at))
                .min_by(f32::total_cmp)?;
            let near = order.partition_point(|at| places[*at].z < top - nearest - 1e-3);
            (order[near..].iter().copied())
                .take_while(|at| places[*at].z <= top + nearest + 1e-3)
                .min_by(|a, b| {
                    let away = |at: usize| {
                        (points.iter())
                            .map(|point| places[at].away(*point))
                            .fold(0.0, f32::max)
                    };
                    away(*a).total_cmp(&away(*b))
                })
        };
        type Laid = Vec<(usize, Vec<[f32; 2]>)>;
        let laid: Vec<[Laid; 2]> = (self.hanging.par_iter().enumerate())
            .map(|(index, own)| {
                let top = self.top_of(index) as f32;
                [&own.held, &own.loose].map(|areas| {
                    (areas.iter())
                        .filter_map(|area| {
                            let points = triangles(area);
                            Some((layer_of(top, &points)?, points))
                        })
                        .collect()
                })
            })
            .collect();
        let overlay = |kind: usize| {
            let mut by: Vec<Vec<&[[f32; 2]]>> = vec![Vec::new(); places.len()];
            for (layer, points) in laid.iter().flat_map(|own| &own[kind]) {
                by[*layer].push(points);
            }
            let mut out = Overlay::default();
            for (place, areas) in places.iter().zip(by) {
                out.starts.push(out.corners.len() as u32);
                let top = if place.top.is_finite() {
                    place.top
                } else {
                    place.z
                };
                out.corners
                    .extend((areas.into_iter().flatten()).map(|[x, y]| [*x, *y, top + OVER]));
            }
            out.starts.push(out.corners.len() as u32);
            out
        };
        Overhangs {
            held: overlay(0),
            loose: overlay(1),
        }
    }
}
