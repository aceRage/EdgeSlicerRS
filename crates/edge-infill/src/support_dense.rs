//! The dense layers of supports in another pattern than straight lines
//! (`support_interface_pattern`), and those layers ironed
//! (`support_ironing`).

use edge_clip::Join;
use edge_extrusion::Flow;
use edge_geom::{ExPolygon, Point2, UNITS_PER_MM, scaled};

use crate::{
    FillError, LoopOrder, concentric, ironing, lines,
    rectilinear::{SCALED_EPSILON, Sweep, fill_lines},
    spiral_inset,
};

/// What the lines of a dense layer make up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DensePattern {
    /// Two sets of lines across one another, each at twice the spacing
    /// (FillRectilinear.cpp `FillGrid`).
    Grid,
    /// Loops along the edge, from the outside in (FillConcentric.cpp).
    Loops,
    /// Such loops in one line (FillSpiralInset.cpp).
    Spiral,
}

/// How far lines may run along the edge to be joined, in mm: any length
/// (FillBase.hpp `FillParams::anchor_length`).
const JOINED_WITHIN: f64 = 1000.0;

/// The lines of `pattern` in `area`, `density` of it covered, a set of
/// them at `angle` radians where they have a direction. They are never
/// fitted to the area (SupportCommon.cpp `fill_expolygons_generate_paths`
/// sets `dont_adjust`), and lie about the origin.
pub fn support_pattern(
    area: &ExPolygon,
    flow: &Flow,
    density: f64,
    angle: f64,
    pattern: DensePattern,
) -> Result<Vec<Vec<Point2>>, FillError> {
    let origin = Point2 { x: 0, y: 0 };
    let line = flow.scaled_spacing();
    let apart = line as f64 / density;
    Ok(match pattern {
        DensePattern::Grid => {
            let inside = edge_clip::offset(std::slice::from_ref(area), -line / 2, Join::MITER)?;
            let rings: Vec<_> = inside.iter().flat_map(ExPolygon::rings).collect();
            let sweeps = [0.0, std::f32::consts::FRAC_PI_2].map(|further| Sweep {
                angle: angle as f32 + further,
                shift: 0,
            });
            let pitch = (2.0 * apart) as i64;
            let least = line + SCALED_EPSILON;
            let rows =
                fill_lines(area, &rings, origin, pitch, least, &sweeps).unwrap_or_else(|| {
                    lines::rows_in_order(
                        &inside,
                        2.0 * apart,
                        &[lines::Rows::everywhere(0.0); 2],
                        &sweeps.map(|sweep| f64::from(sweep.angle)),
                    )
                });
            let joined = scaled(JOINED_WITHIN);
            let joining = lines::Joining {
                max_link: joined,
                anchor: joined,
                ..lines::Joining::default()
            };
            lines::connected(rows, &inside, line as f64, joining)
        }
        DensePattern::Loops => concentric::loops(
            area,
            flow.spacing,
            apart / UNITS_PER_MM,
            None,
            origin,
            LoopOrder::Default,
        )?,
        DensePattern::Spiral => spiral_inset::wind_evenly(area, line, apart, origin)?
            .into_iter()
            .map(|line| line.points)
            .collect(),
    })
}

/// The lines that iron `area`, the top of a support's dense layers:
/// `spacing` mm apart, straight ones at `angle` radians or loops
/// (SupportCommon.cpp `generate_ironing`).
pub fn iron_support(
    area: &ExPolygon,
    spacing: f64,
    angle: f64,
    loops: bool,
) -> Result<Vec<Vec<Point2>>, FillError> {
    let origin = Point2 { x: 0, y: 0 };
    Ok(if loops {
        concentric::loops(area, spacing, spacing, None, origin, LoopOrder::Default)?
    } else {
        ironing::rectilinear(area, spacing, angle, origin)?
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use edge_geom::{Polygon, unscaled};

    fn square(side: f64) -> ExPolygon {
        ExPolygon {
            contour: Polygon {
                points: [(0.0, 0.0), (side, 0.0), (side, side), (0.0, side)]
                    .map(|(x, y)| Point2::from_mm(x, y))
                    .to_vec(),
            },
            holes: Vec::new(),
        }
    }

    fn length(lines: &[Vec<Point2>]) -> f64 {
        (lines.iter().flat_map(|line| line.windows(2)))
            .map(|pair| {
                let (dx, dy) = (pair[1].x - pair[0].x, pair[1].y - pair[0].y);
                unscaled(dx).hypot(unscaled(dy))
            })
            .sum()
    }

    #[test]
    fn every_pattern_covers_its_share_of_the_area() {
        let flow = Flow::new(0.42, 0.2, 0.4).unwrap();
        for pattern in [
            DensePattern::Grid,
            DensePattern::Loops,
            DensePattern::Spiral,
        ] {
            for density in [0.4, 1.0] {
                let lines = support_pattern(&square(20.0), &flow, density, 0.0, pattern).unwrap();
                let covered = length(&lines) * flow.spacing / 400.0;
                assert!(
                    (covered / density - 1.0).abs() < 0.12,
                    "{pattern:?} at {density}: {covered}"
                );
            }
        }
    }

    #[test]
    fn a_grid_runs_both_ways_through_the_middle() {
        let flow = Flow::new(0.42, 0.2, 0.4).unwrap();
        let density = flow.spacing / 2.0;
        let lines = support_pattern(&square(20.0), &flow, density, 0.0, DensePattern::Grid);
        // Rows of each set 4 mm apart, counted from the origin.
        let mut rows = [0; 2];
        for pair in lines.unwrap().iter().flat_map(|line| line.windows(2)) {
            let (dx, dy) = (pair[1].x - pair[0].x, pair[1].y - pair[0].y);
            if unscaled(dx).hypot(unscaled(dy)) < 15.0 {
                continue;
            }
            let along = usize::from(dx.abs() < dy.abs());
            let at = unscaled([pair[0].y, pair[0].x][along]);
            let off = at / 4.0 - (at / 4.0).round();
            assert!(off.abs() < 1e-3 || !(1.0..19.0).contains(&at), "{at}");
            rows[along] += 1;
        }
        assert_eq!(rows, [4, 4]);
    }

    #[test]
    fn ironing_lines_lie_as_close_as_asked() {
        for loops in [false, true] {
            let lines = iron_support(&square(10.0), 0.1, 0.0, loops).unwrap();
            let apart = 100.0 / length(&lines);
            assert!((apart - 0.1).abs() < 0.004, "{loops}: {apart}");
        }
    }
}
