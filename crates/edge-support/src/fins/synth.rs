//! Parts for the tests of what stands beside one, by their layers alone.

use edge_geom::{ExPolygon, Point2, Polygon};

use super::{EPSILON, Layer, Vec2, in_mm};

pub(crate) fn ring(points: impl IntoIterator<Item = Vec2>) -> ExPolygon {
    ExPolygon {
        contour: Polygon {
            points: (points.into_iter())
                .map(|at| Point2::from_mm(at[0], at[1]))
                .collect(),
        },
        holes: Vec::new(),
    }
}

pub(crate) fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> ExPolygon {
    ring([[x0, y0], [x1, y0], [x1, y1], [x0, y1]])
}

/// A part by its layers' tops, heights and outlines, each of those cut in
/// the middle of its layer.
pub(crate) struct Synth(pub(crate) Vec<(f64, f64, Vec<ExPolygon>)>);

impl Synth {
    pub(crate) fn new(heights: &[f64], section: impl Fn(f64) -> Vec<ExPolygon>) -> Self {
        let mut z = 0.0;
        let layers = heights.iter().map(|height| {
            let islands = section(z + 0.5 * height);
            z += height;
            (z, *height, islands)
        });
        Self(layers.collect())
    }

    pub(crate) fn layers(&self) -> Vec<Layer<'_>> {
        (self.0.iter())
            .map(|(top, height, islands)| Layer {
                top: *top,
                height: *height,
                islands,
            })
            .collect()
    }

    /// The first layer that reaches past `x`.
    pub(crate) fn ceiling(&self, x: f64) -> usize {
        let past = |at: &Point2| in_mm(*at)[0] > x;
        (self.0.iter())
            .position(|(_, _, islands)| {
                (islands.iter()).any(|island| island.contour.points.iter().any(past))
            })
            .unwrap()
    }
}

pub(crate) fn even(top: f64, height: f64) -> Vec<f64> {
    vec![height; (top / height + EPSILON) as usize]
}

/// How much two sets of regions have in common.
pub(crate) fn both(a: &[ExPolygon], b: &[ExPolygon]) -> f64 {
    let met = edge_clip::intersection(a, b).unwrap();
    met.iter().map(ExPolygon::area_mm2).sum()
}
