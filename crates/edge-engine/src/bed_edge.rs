//! Beds that are no box: round ones, and those with a corner cut off or
//! more than four of them.
//!
//! The box round a round bed has corners the nozzle cannot get to, or gets
//! to beside the bed. Nothing is printed there (BuildVolume.cpp
//! `object_state`, `all_paths_inside`).

use edge_config::Settings;
use edge_geom::{Point2, convex_hull, unscaled};

/// `BuildVolume::BedEpsilon`, in mm.
const NEAR: f64 = 3e-4;

/// The edge of a bed that is no box, in mm.
#[derive(Clone, Debug, PartialEq)]
pub enum Edge {
    Round {
        middle: [f64; 2],
        radius: f64,
    },
    /// The corners, counter-clockwise. A bed with a notch is taken for
    /// what lies round it, as there.
    Cornered(Vec<[f64; 2]>),
}

impl Edge {
    /// From `printable_area`; none for a box, or where the settings do not
    /// say how large the bed is.
    pub fn in_settings(settings: &Settings) -> Option<Self> {
        let corners = corners(settings)?;
        let round_them = convex_hull(corners.iter().map(|at| Point2::from_mm(at[0], at[1])));
        let hull: Vec<[f64; 2]> = (round_them.points.iter())
            .map(|corner| [unscaled(corner.x), unscaled(corner.y)])
            .collect();
        if hull.len() < 3 {
            return None;
        }
        let span = |axis: usize| {
            let of = || corners.iter().map(|corner| corner[axis]);
            [
                of().fold(f64::INFINITY, f64::min),
                of().fold(f64::NEG_INFINITY, f64::max),
            ]
        };
        let (across, deep) = (span(0), span(1));
        let box_area = (across[1] - across[0]) * (deep[1] - deep[0]);
        if (area(&hull) - box_area).abs() < 1e-3 {
            return None;
        }
        // A circle is written as many corners, each rounded a little, and
        // their sides are nowhere far inside it.
        let middle = [(across[0] + across[1]) / 2.0, (deep[0] + deep[1]) / 2.0];
        let from = |at: [f64; 2]| (at[0] - middle[0]).hypot(at[1] - middle[1]);
        let radius = corners
            .iter()
            .map(|corner| from(*corner))
            .fold(0.0, f64::max);
        let round = corners.len() > 3
            && (sides(&corners)).all(|(a, b)| {
                radius - from(b) <= 0.01
                    && radius - from([(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]) <= 3.0
            });
        Some(match round {
            true => Self::Round { middle, radius },
            false => Self::Cornered(hull),
        })
    }

    /// How far beyond the edge a point is, in mm; 0 or less on the bed.
    pub(crate) fn beyond(&self, at: [f64; 2]) -> f64 {
        match self {
            Self::Round { middle, radius } => (at[0] - middle[0]).hypot(at[1] - middle[1]) - radius,
            Self::Cornered(corners) => sides(corners)
                .map(|(a, b)| {
                    let (x, y) = (b[0] - a[0], b[1] - a[1]);
                    (y * (at[0] - a[0]) - x * (at[1] - a[1])) / x.hypot(y)
                })
                .fold(f64::NEG_INFINITY, f64::max),
        }
    }

    /// Whether a point is off the bed.
    pub(crate) fn off(&self, at: [f64; 2]) -> bool {
        self.beyond(at) > NEAR
    }

    /// What to say of a print that goes `over` the edge in mm, the furthest
    /// at a point; none where it does not.
    pub(crate) fn refusal(&self, (over, [x, y]): (f64, [f64; 2])) -> Option<String> {
        if over <= NEAR {
            return None;
        }
        let bed = match self {
            Self::Round { middle, radius } => format!(
                "which is round, {radius:.0} mm from its middle at {} x {} mm to its edge",
                middle[0], middle[1]
            ),
            Self::Cornered(_) => "which has a corner cut off there".to_owned(),
        };
        Some(format!(
            "the print reaches {x:.1} x {y:.1} mm, {over:.1} mm off the bed, {bed}; no G-code \
             was written"
        ))
    }
}

/// The corners of `printable_area`, as given.
pub(crate) fn corners(settings: &Settings) -> Option<Vec<[f64; 2]>> {
    (settings.texts("printable_area")?.iter())
        .map(|corner| {
            let (x, y) = corner.split_once('x')?;
            Some([x.trim().parse().ok()?, y.trim().parse().ok()?])
        })
        .collect()
}

/// The sides of a closed outline, each with the corner it starts at.
fn sides(corners: &[[f64; 2]]) -> impl Iterator<Item = ([f64; 2], [f64; 2])> {
    let next = corners.iter().cycle().skip(1);
    corners.iter().copied().zip(next.copied())
}

fn area(corners: &[[f64; 2]]) -> f64 {
    sides(corners)
        .map(|(a, b)| a[0] * b[1] - b[0] * a[1])
        .sum::<f64>()
        / 2.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edge(corners: &[[f64; 2]]) -> Option<Edge> {
        let corners: Vec<String> = (corners.iter())
            .map(|[x, y]| format!("\"{x}x{y}\""))
            .collect();
        let area = format!(r#"{{"printable_area": [{}]}}"#, corners.join(", "));
        Edge::in_settings(&Settings::from_json(&area).unwrap())
    }

    fn left_by(edge: &Edge, points: &[[f64; 2]]) -> Option<String> {
        let over = points.iter().map(|at| (edge.beyond(*at), *at));
        edge.refusal(over.max_by(|a, b| a.0.total_cmp(&b.0))?)
    }

    #[test]
    fn a_box_has_no_edge_of_its_own() {
        assert_eq!(
            edge(&[[0.5, 1.0], [270.5, 1.0], [270.5, 271.0], [0.5, 271.0]]),
            None
        );
        // Nor one with a corner more along a side.
        assert_eq!(
            edge(&[
                [0.0, 0.0],
                [90.0, 0.0],
                [200.0, 0.0],
                [200.0, 200.0],
                [0.0, 200.0]
            ]),
            None
        );
        assert_eq!(Edge::in_settings(&Settings::from_json("{}").unwrap()), None);
    }

    #[test]
    fn a_round_bed_ends_at_its_radius() {
        // 72 corners written to four places, as the profiles have them.
        let corners: Vec<[f64; 2]> = (0..72)
            .map(|at| {
                let (sin, cos) = (f64::from(at) * 5.0).to_radians().sin_cos();
                [cos, sin].map(|part| (150.0 * part * 1e4).round() / 1e4)
            })
            .collect();
        let round = edge(&corners).unwrap();
        assert!(matches!(&round, Edge::Round { radius, .. } if (radius - 150.0).abs() < 1e-3));
        // Between two corners the circle counts, not the side.
        let (sin, cos) = 2.5_f64.to_radians().sin_cos();
        let at = |far: f64| [far * cos, far * sin];
        assert_eq!(left_by(&round, &[at(149.99)]), None);
        // On the box round the bed, but not on the bed.
        let said = left_by(&round, &[[0.0, 0.0], [110.0, 110.0]]).unwrap();
        assert!(
            said.starts_with(
                "the print reaches 110.0 x 110.0 mm, 5.6 mm off the bed, which is round"
            ),
            "{said}"
        );
    }

    #[test]
    fn a_cut_corner_is_no_bed() {
        let cut = edge(&[
            [0.0, 0.0],
            [200.0, 0.0],
            [200.0, 180.0],
            [180.0, 200.0],
            [0.0, 200.0],
        ]);
        let cut = cut.unwrap();
        assert_eq!(left_by(&cut, &[[190.0, 190.0], [0.0, 200.0]]), None);
        let said = left_by(&cut, &[[195.0, 195.0]]).unwrap();
        assert!(
            said.contains("7.1 mm off the bed, which has a corner cut off there"),
            "{said}"
        );
    }
}
