//! The dense layers of supports in another pattern than straight lines
//! (`support_interface_pattern`), those layers ironed
//! (`support_ironing`), and a support's body in honeycomb
//! (`support_base_pattern`).

use edge_clip::Join;
use edge_extrusion::Flow;
use edge_geom::{ExPolygon, Point2, UNITS_PER_MM, scaled};

use crate::{
    FillError, LoopOrder, concentric, curves, ironing, lines,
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

/// Honeycomb in `area`, `density` of it covered by lines `spacing` mm wide,
/// turned by `angle` radians. The cells lie on one grid about the origin,
/// so that they stand on those of the layer below, and their ends are
/// joined along the edge at any length (FillHoneycomb.cpp, as SupportCommon.cpp
/// `fill_expolygons_generate_paths` asks for it).
pub fn support_cells(
    area: &ExPolygon,
    spacing: f64,
    density: f64,
    angle: f64,
) -> Result<Vec<Vec<Point2>>, FillError> {
    let line = scaled(spacing);
    let joined = scaled(JOINED_WITHIN);
    let joining = lines::Joining {
        max_link: joined,
        anchor: joined,
        ..lines::Joining::default()
    };
    let mut out = Vec::new();
    for inside in edge_clip::offset(std::slice::from_ref(area), -line / 2, Join::MITER)? {
        let points = &inside.contour.points;
        let Some(first) = points.first() else {
            continue;
        };
        let bounds = points.iter().fold((*first, *first), |(low, high), p| {
            let least = Point2 {
                x: low.x.min(p.x),
                y: low.y.min(p.y),
            };
            let most = Point2 {
                x: high.x.max(p.x),
                y: high.y.max(p.y),
            };
            (least, most)
        });
        // A quarter turn on from the angle asked for (`_infill_direction`).
        let turn = angle + std::f64::consts::FRAC_PI_2;
        let cells = curves::honeycomb(bounds, spacing, density, turn);
        let pieces = edge_clip::clip_lines(&cells, std::slice::from_ref(&inside))?;
        let inside = std::slice::from_ref(&inside);
        out.extend(lines::connected(pieces, inside, line as f64, joining));
    }
    Ok(out)
}

/// Gyroid in `area`, `density` of it covered, on the layer that ends at `z`
/// mm, joined along the edge at any length (FillGyroid.cpp, as
/// Stabilizers.cpp asks for it, at 45 degrees, which are the pattern's own).
pub fn support_waves(
    area: &ExPolygon,
    flow: &Flow,
    density: f64,
    z: f64,
) -> Result<Vec<Vec<Point2>>, FillError> {
    let line = flow.scaled_spacing();
    let joined = scaled(JOINED_WITHIN);
    let joining = lines::Joining {
        max_link: joined,
        anchor: joined,
        ..lines::Joining::default()
    };
    let mut out = Vec::new();
    for inside in edge_clip::offset(std::slice::from_ref(area), -line / 2, Join::MITER)? {
        let Some(bounds) = inside.extents() else {
            continue;
        };
        let waves = curves::gyroid(bounds, flow.spacing, density, z, None);
        let inside = std::slice::from_ref(&inside);
        let mut pieces = edge_clip::clip_lines(&waves, inside)?;
        pieces.retain(|piece| {
            let long: f64 = (piece.windows(2))
                .map(|pair| ((pair[1].x - pair[0].x) as f64).hypot((pair[1].y - pair[0].y) as f64))
                .sum();
            long >= 0.8 * line as f64
        });
        out.extend(lines::connected(pieces, inside, line as f64, joining));
    }
    Ok(out)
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

    #[test]
    fn waves_fill_as_much_as_they_are_asked_to_and_swing_with_the_height() {
        let flow = Flow::new(0.42, 0.2, 0.4).unwrap();
        let area = square(30.0);
        let laid = |z: f64| support_waves(&area, &flow, 0.2, z).unwrap();
        let share = length(&laid(1.0)) * flow.spacing / 900.0;
        assert!((0.15..0.3).contains(&share), "{share}");
        assert_ne!(laid(1.0), laid(3.0));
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
    fn honeycomb_covers_its_share_on_cells_that_do_not_move() {
        // The lines of a 0.377 mm spacing, 2.5 mm between them.
        let (line, density) = (0.377, 0.377 / 2.877);
        let cells = |side: f64| support_cells(&square(side), line, density, 0.0).unwrap();
        // A column of half cells runs four sides in the height of three, so
        // a third more is laid than straight lines as far apart would be;
        // the way along the edge from one column to the next comes on top.
        let covered = length(&cells(60.0)) * line / 3600.0;
        assert!(
            (4.0 / 3.0 - 0.02..1.45).contains(&(covered / density)),
            "{covered}"
        );
        // The corners of the cells of a smaller area are those of a larger
        // one's, so that what draws in upwards stands on what is beneath.
        let within = |lines: Vec<Vec<Point2>>| -> std::collections::BTreeSet<(i64, i64)> {
            (lines.into_iter().flatten())
                .filter(|p| {
                    let (x, y) = (unscaled(p.x), unscaled(p.y));
                    (1.0..19.0).contains(&x) && (1.0..19.0).contains(&y)
                })
                .map(|p| (p.x, p.y))
                .collect()
        };
        let (small, large) = (within(cells(20.0)), within(cells(60.0)));
        assert!(small.len() > 40, "{}", small.len());
        assert_eq!(small, large);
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
