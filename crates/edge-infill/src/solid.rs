//! Solid fill of one area by itself, for layers that are not the part's own
//! (a curved top's: CurvedTops.cpp `curved_tops_fill`): the same loops and
//! swept lines as [`crate::fill`] lays, from what they need alone.

use edge_clip::{ClipError, Join};
use edge_extrusion::Flow;
use edge_geom::{ExPolygon, Point2, scaled};

use crate::concentric::{self, LoopOrder};
use crate::fill::{LINES_INSET, SCALED_EPSILON, TURN_INSET, whole_pitch};
use crate::lines;

/// Loops along the edges of `area`, from the outside in, each a `flow`'s
/// spacing from the next and ending where it begins. Of loops beside each
/// other the one nearest `from` comes first.
///
/// These are not fitted to the area's width: the reference asks for loops
/// that are (`use_arachne`) but not for the spacing to be fitted
/// (`dont_adjust` stays set), and FillConcentric.cpp then lays plain ones.
pub fn solid_loops(
    area: &ExPolygon,
    flow: &Flow,
    from: Point2,
) -> Result<Vec<Vec<Point2>>, ClipError> {
    let spacing = flow.spacing;
    concentric::loops(area, spacing, spacing, None, from, LoopOrder::Default)
}

/// Lines across `area` at `angle` (radians), swept from one side to the
/// other and joined at the edge, however far apart their ends are there
/// (`FillMonotonic`). They lie on the grid through `middle`: that of the
/// box round all that is filled with it.
pub fn solid_lines(
    area: &ExPolygon,
    flow: &Flow,
    angle: f64,
    middle: Point2,
) -> Result<Vec<Vec<Point2>>, ClipError> {
    let outer = edge_clip::offset(
        std::slice::from_ref(area),
        -scaled(LINES_INSET * flow.spacing),
        Join::MITER,
    )?;
    let inner = edge_clip::offset(&outer, -scaled(TURN_INSET * flow.spacing), Join::MITER)?;
    let pitch = whole_pitch(flow, flow.spacing);
    let (sin, cos) = angle.sin_cos();
    let first = (middle.y as f64 * cos - middle.x as f64 * sin).round()
        + ((pitch + SCALED_EPSILON) / 2.0).floor();
    let unlimited = edge_geom::Coord::MAX / 4;
    let order = lines::Order::Monotonic;
    Ok(lines::paths_turned(
        &outer, &inner, pitch, first, angle, unlimited, order,
    ))
}

#[cfg(test)]
mod tests {
    use edge_geom::Polygon;

    use super::*;

    fn square(side: f64) -> ExPolygon {
        let at = |x: f64, y: f64| Point2::from_mm(30.0 + x, 40.0 + y);
        ExPolygon {
            contour: Polygon {
                points: vec![at(0.0, 0.0), at(side, 0.0), at(side, side), at(0.0, side)],
            },
            holes: Vec::new(),
        }
    }

    fn laid(lines: &[Vec<Point2>], flow: &Flow) -> f64 {
        let length = |line: &Vec<Point2>| -> f64 {
            (line.windows(2))
                .map(|p| ((p[1].x - p[0].x) as f64).hypot((p[1].y - p[0].y) as f64) / 1e6)
                .sum()
        };
        lines.iter().map(length).sum::<f64>() * flow.spacing
    }

    #[test]
    fn both_cover_the_area_once() {
        let (area, flow) = (square(12.0), Flow::new(0.42, 0.2, 0.4).unwrap());
        let loops = solid_loops(&area, &flow, Point2::from_mm(36.0, 46.0)).unwrap();
        assert!(loops.iter().all(|ring| ring.first() == ring.last()));
        assert!((laid(&loops, &flow) - 144.0).abs() < 3.0);
        for angle in [45.0f64, 135.0] {
            let lines = solid_lines(
                &area,
                &flow,
                angle.to_radians(),
                Point2::from_mm(36.0, 46.0),
            )
            .unwrap();
            // Joined at the edge: few lines, not one a row.
            assert!(lines.len() <= 3, "{}", lines.len());
            assert!((laid(&lines, &flow) - 144.0).abs() < 8.0);
        }
    }
}
