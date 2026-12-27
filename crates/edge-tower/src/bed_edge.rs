//! Keeping the tower on a bed that is no box: round, with corners cut off,
//! or with more than four (Orca #15146; PartPlate.cpp
//! `fit_prime_tower_onto_bed`, WipeTower.cpp `move_box_inside_polygon`).

use edge_config::Settings;
use edge_geom::{Point2, Polygon, convex_hull, unscaled};

/// The bed's edge as its corners, counter-clockwise, round what notches it
/// has.
#[derive(Clone, Debug)]
pub struct BedEdge(Vec<[f64; 2]>);

impl BedEdge {
    /// From `printable_area`; none for a box (`outline_fills_bounding_box`).
    pub fn of(settings: &Settings) -> Option<Self> {
        let corners = (settings.texts("printable_area")?.iter())
            .map(|corner| {
                let (x, y) = corner.split_once('x')?;
                Some(Point2::from_mm(
                    x.trim().parse().ok()?,
                    y.trim().parse().ok()?,
                ))
            })
            .collect::<Option<Vec<Point2>>>()?;
        let round = convex_hull(corners);
        let span = |of: fn(&Point2) -> i64| {
            let all = || round.points.iter().map(of);
            unscaled(all().max().unwrap_or(0) - all().min().unwrap_or(0))
        };
        let whole = span(|p| p.x) * span(|p| p.y);
        if round.points.len() < 3 || round.signed_area_mm2().abs() >= whole * (1.0 - 1e-4) {
            return None;
        }
        Some(Self(
            (round.points.iter())
                .map(|p| [unscaled(p.x), unscaled(p.y)])
                .collect(),
        ))
    }

    fn sides(&self) -> impl Iterator<Item = ([f64; 2], [f64; 2])> {
        let next = self.0.iter().cycle().skip(1);
        self.0.iter().copied().zip(next.copied())
    }

    /// Whether a box `[min_x, min_y, max_x, max_y]` in mm is on the bed.
    fn holds(&self, [x0, y0, x1, y1]: [f64; 4]) -> bool {
        self.sides().all(|(a, b)| {
            let (x, y) = (b[0] - a[0], b[1] - a[1]);
            [[x0, y0], [x1, y0], [x1, y1], [x0, y1]]
                .iter()
                .all(|p| x * (p[1] - a[1]) - y * (p[0] - a[0]) >= -1e-4 * x.hypot(y))
        })
    }

    /// How far inside the edge a point is; less than nothing beyond it.
    pub(crate) fn within(&self, at: [f64; 2]) -> f64 {
        self.sides()
            .map(|(a, b)| {
                let (x, y) = (b[0] - a[0], b[1] - a[1]);
                (x * (at[1] - a[1]) - y * (at[0] - a[0])) / x.hypot(y)
            })
            .fold(f64::INFINITY, f64::min)
    }

    /// How far a box has to go to be `margin` mm inside the edge, straight
    /// towards the bed's middle; not at all where it is, or fits nowhere.
    pub fn pull_in(&self, [x0, y0, x1, y1]: [f64; 4], margin: f64) -> [f64; 2] {
        let at = |part: f64, [x, y]: [f64; 2]| {
            [
                x0 - margin + part * x,
                y0 - margin + part * y,
                x1 + margin + part * x,
                y1 + margin + part * y,
            ]
        };
        let middle = |axis: usize| {
            let of = || self.0.iter().map(move |corner| corner[axis]);
            (of().fold(f64::INFINITY, f64::min) + of().fold(f64::NEG_INFINITY, f64::max)) / 2.0
        };
        let way = [middle(0) - (x0 + x1) / 2.0, middle(1) - (y0 + y1) / 2.0];
        if self.holds(at(0.0, way)) || !self.holds(at(1.0, way)) {
            return [0.0; 2];
        }
        let (mut off, mut on) = (0.0, 1.0);
        for _ in 0..12 {
            let half = (off + on) / 2.0;
            if self.holds(at(half, way)) {
                on = half;
            } else {
                off = half;
            }
        }
        [on * way[0], on * way[1]]
    }

    /// What lies beyond each side, from `margin` mm inside it, as something
    /// to keep clear of.
    pub(crate) fn beyond(&self, margin: f64) -> Vec<Polygon> {
        const FAR: f64 = 1e4;
        self.sides()
            .map(|(a, b)| {
                let (x, y) = (b[0] - a[0], b[1] - a[1]);
                let long = x.hypot(y);
                let (along, out) = ([x / long, y / long], [y / long, -x / long]);
                let point = |by: f64, away: f64| {
                    Point2::from_mm(
                        a[0] + by * along[0] + away * out[0],
                        a[1] + by * along[1] + away * out[1],
                    )
                };
                Polygon {
                    points: vec![
                        point(-FAR, -margin),
                        point(-FAR, FAR),
                        point(FAR, FAR),
                        point(FAR, -margin),
                    ],
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round(radius: f64) -> Settings {
        let corners: Vec<String> = (0..72)
            .map(|k| {
                let turn = f64::from(k) * std::f64::consts::PI / 36.0;
                format!("\"{:.4}x{:.4}\"", radius * turn.cos(), radius * turn.sin())
            })
            .collect();
        let corners = corners.join(",");
        Settings::from_json(&format!("{{\"printable_area\":[{corners}]}}")).unwrap()
    }

    #[test]
    fn a_tower_in_the_corner_of_a_round_beds_box_goes_onto_the_bed() {
        let edge = BedEdge::of(&round(100.0)).unwrap();
        let tower = [40.0, 70.0, 100.0, 100.0];
        let [x, y] = edge.pull_in(tower, 1.0);
        // Straight to the middle, as far as the corner at the far right
        // needs.
        assert!((x / y - 70.0 / 85.0).abs() < 1e-9, "{x} {y}");
        let corner = (tower[2] + 1.0 + x).hypot(tower[3] + 1.0 + y);
        assert!((99.8..=100.0).contains(&corner), "{corner}");
        assert_eq!(edge.pull_in([-30.0, -30.0, 30.0, 30.0], 1.0), [0.0; 2]);
        // Nowhere to go.
        assert_eq!(edge.pull_in([0.0, 0.0, 190.0, 190.0], 1.0), [0.0; 2]);
    }

    #[test]
    fn a_box_has_no_edge_of_its_own() {
        let settings = r#"{"printable_area":["0x0","250x0","250x250","0x250"]}"#;
        let settings = Settings::from_json(settings).unwrap();
        assert!(BedEdge::of(&settings).is_none());
    }
}
