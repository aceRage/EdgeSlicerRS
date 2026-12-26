//! A contoured line's heights, by where its points are
//! (ContourZ.hpp `ContourZSamples`).

use std::collections::HashMap;

use edge_geom::{Point2, unscaled};

/// The points a line was contoured at, each with how far above its
/// layer's top it is laid (negative below), in mm.
///
/// As in the reference, the heights are kept apart from the line and
/// looked up by where a point is, not by its place in the line: between
/// contouring and writing, a loop is opened at its seam, turned about,
/// and cut short by the seam gap, which leaves its points where they
/// were and adds at most one between two of them, and that one is found
/// along the stretch it lies on.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Profile {
    points: Vec<Point2>,
    heights: Vec<f32>,
    index: HashMap<Point2, f32>,
    curved: Option<Curved>,
}

/// What a line of a curved top has besides (CurvedTops.cpp; the
/// `curved_top` fields of `ContourZSamples`). Its heights say where it is
/// laid, millimetres under its layer's top and more, and not how tall it is.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Curved {
    /// How much of its plastic is laid at each point.
    pub flow: Vec<f32>,
    /// How far over the layer's top every way to a line goes, clear of all
    /// that is printed, in mm.
    pub safe: f64,
    /// The most it is laid at, and wiped back along, in mm/s.
    pub speed: f64,
    pub wipe_speed: f64,
    /// The last line: the nozzle is lifted off it before anything else.
    pub last: bool,
    /// What is written before the first line; ends in a line break.
    pub comment: String,
}

impl Profile {
    /// From the points and their heights, in the line's order. Where a
    /// line passes the same place twice (a loop's two ends), the first
    /// height is kept (`ContourZSamples::build_index`).
    pub fn new(points: Vec<Point2>, heights: Vec<f32>) -> Self {
        debug_assert_eq!(points.len(), heights.len());
        let mut index = HashMap::with_capacity(points.len());
        for (point, height) in points.iter().zip(&heights) {
            index.entry(*point).or_insert(*height);
        }
        Self {
            points,
            heights,
            index,
            curved: None,
        }
    }

    /// A line of a curved top. `curved.flow` has a share for each point.
    pub fn curved(points: Vec<Point2>, heights: Vec<f32>, curved: Curved) -> Self {
        debug_assert_eq!(points.len(), curved.flow.len());
        Self {
            curved: Some(curved),
            ..Self::new(points, heights)
        }
    }

    /// What it has as a line of a curved top, where it is one.
    pub fn as_curved(&self) -> Option<&Curved> {
        self.curved.as_ref()
    }

    /// How much of its plastic a curved top's line has at `point`, found as
    /// its height is (`ContourZSamples::flow_at`); all of it on any other.
    pub fn flow_at(&self, point: Point2) -> f64 {
        let Some(curved) = &self.curved else {
            return 1.0;
        };
        match self.points.iter().position(|own| *own == point) {
            Some(at) => f64::from(curved.flow[at]),
            None => self.along(&curved.flow, point).unwrap_or(1.0),
        }
    }

    /// The same line laid elsewhere.
    pub fn moved(&self, by: Point2) -> Self {
        let points = (self.points.iter())
            .map(|at| Point2 {
                x: at.x + by.x,
                y: at.y + by.y,
            })
            .collect();
        Self {
            curved: self.curved.clone(),
            ..Self::new(points, self.heights.clone())
        }
    }

    pub fn points(&self) -> &[Point2] {
        &self.points
    }

    pub fn heights(&self) -> &[f32] {
        &self.heights
    }

    pub fn is_empty(&self) -> bool {
        self.points.is_empty()
    }

    /// How far above the layer's top the line is at `point`, in mm: the
    /// height kept for it, or for a point that is none of the line's
    /// own, the height along the nearest stretch between two of them
    /// (`ContourZSamples::z_at`).
    pub fn at(&self, point: Point2) -> f64 {
        if let Some(height) = self.index.get(&point) {
            return f64::from(*height);
        }
        self.along(&self.heights, point).unwrap_or(0.0)
    }

    /// What `values`, one for each point, come to at `point` along the
    /// nearest stretch between two of them.
    fn along(&self, values: &[f32], point: Point2) -> Option<f64> {
        let first = values.first()?;
        let (qx, qy) = (unscaled(point.x), unscaled(point.y));
        let mut best = (f64::MAX, f64::from(*first));
        for (pair, values) in self.points.windows(2).zip(values.windows(2)) {
            let (ax, ay) = (unscaled(pair[0].x), unscaled(pair[0].y));
            let (bx, by) = (unscaled(pair[1].x), unscaled(pair[1].y));
            let (abx, aby) = (bx - ax, by - ay);
            let length = abx * abx + aby * aby;
            let t = if length > 0.0 {
                (((qx - ax) * abx + (qy - ay) * aby) / length).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let (fx, fy) = (ax + abx * t, ay + aby * t);
            let away = (qx - fx) * (qx - fx) + (qy - fy) * (qy - fy);
            if away < best.0 {
                let (a, b) = (f64::from(values[0]), f64::from(values[1]));
                best = (away, a + t * (b - a));
            }
        }
        Some(best.1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heights_are_found_by_place_and_between_places() {
        let points = vec![
            Point2::from_mm(0.0, 0.0),
            Point2::from_mm(1.0, 0.0),
            Point2::from_mm(1.0, 1.0),
            Point2::from_mm(0.0, 0.0),
        ];
        let profile = Profile::new(points, vec![-0.1, -0.05, 0.0, -0.08]);
        // The loop's two ends are one place: the first height stands.
        assert!((profile.at(Point2::from_mm(0.0, 0.0)) + 0.1).abs() < 1e-6);
        assert!((profile.at(Point2::from_mm(1.0, 1.0))).abs() < 1e-9);
        // A point a seam split put in, part way along a stretch.
        assert!((profile.at(Point2::from_mm(0.25, 0.0)) + 0.0875).abs() < 1e-6);
        assert!((profile.at(Point2::from_mm(1.0, 0.5)) + 0.025).abs() < 1e-6);
        assert_eq!(Profile::default().at(Point2::from_mm(1.0, 1.0)), 0.0);
    }

    #[test]
    fn a_curved_tops_line_has_its_own_plastic_at_each_point() {
        let at = |x: f64| Point2::from_mm(x, 0.0);
        let plain = Profile::new(vec![at(0.0), at(1.0)], vec![-1.0, -2.0]);
        assert!(plain.as_curved().is_none() && plain.flow_at(at(0.5)) == 1.0);
        let curved = Curved {
            flow: vec![2.0, 1.0],
            safe: 1.5,
            ..Curved::default()
        };
        let line = Profile::curved(vec![at(0.0), at(1.0)], vec![-1.0, -2.0], curved);
        assert!((line.flow_at(at(0.25)) - 1.75).abs() < 1e-6 && line.flow_at(at(1.0)) == 1.0);
        let moved = line.moved(at(3.0));
        assert!((moved.flow_at(at(3.0)) - 2.0).abs() < 1e-6);
        assert_eq!(moved.as_curved().unwrap().safe, 1.5);
    }
}
