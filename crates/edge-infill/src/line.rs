//! The `line` pattern: a port of FillLine.cpp. Unlike rectilinear its lines
//! lean, every other one, so that each runs from one end of a gap to the
//! other, and it joins them with straight steps from end to end, not along
//! the walls.

use edge_clip::{ClipError, Join};
use edge_geom::{Coord, ExPolygon, Point2};

/// `SCALED_EPSILON`.
const NEAR: Coord = 100;
/// How far past the area the lines are cut, so that one along its very edge
/// is kept (`scale_(0.02)`).
const PAST: Coord = 20_000;
/// How much of its spacing a line reaches past the area
/// (`INFILL_OVERLAP_OVER_SPACING`).
const OVERLAP: f32 = 0.3;

/// The lines over `area`, turned so that they stand upright, and about the
/// point their grid is counted from. `spacing` is that of two lines beside
/// one another, in whole units.
pub(crate) fn lines(
    area: &ExPolygon,
    spacing: Coord,
    density: f64,
) -> Result<Vec<Vec<Point2>>, ClipError> {
    let points = &area.contour.points;
    let Some(&first) = points.first() else {
        return Ok(Vec::new());
    };
    let (low, high) = points.iter().fold((first, first), |(low, high), p| {
        let low = Point2 {
            x: low.x.min(p.x),
            y: low.y.min(p.y),
        };
        let high = Point2 {
            x: high.x.max(p.x),
            y: high.y.max(p.y),
        };
        (low, high)
    });
    let apart = (spacing as f64 / density) as Coord;
    if apart <= 0 {
        return Ok(Vec::new());
    }
    // `align_to_grid`.
    let on_grid = |v: Coord| v.div_euclid(apart) * apart;
    let low = Point2 {
        x: on_grid(low.x),
        y: on_grid(low.y),
    };
    let lean = apart - spacing;
    let mut laid = Vec::new();
    let mut x = low.x;
    while x <= high.x + NEAR {
        let lean = if laid.len() % 2 == 1 { lean } else { 0 };
        laid.push(vec![
            Point2 {
                x: x - lean,
                y: low.y,
            },
            Point2 {
                x: x + lean,
                y: high.y,
            },
        ]);
        x += apart;
    }
    let one = std::slice::from_ref(area);
    let mut laid = edge_clip::clip_lines(&laid, &edge_clip::offset(one, PAST, Join::MITER)?)?;
    let extra = (spacing as f32 * OVERLAP + 0.5).floor() as Coord;
    for line in &mut laid {
        if line.first().map(|p| p.y) > line.last().map(|p| p.y) {
            line.reverse();
        }
        if let Some(low) = line.first_mut() {
            low.y -= extra;
        }
        if let Some(high) = line.last_mut() {
            high.y += extra;
        }
    }

    // Joined where the next one starts a gap further on, or as much nearer
    // or further as they lean, and the step stays inside.
    let within = edge_clip::offset(one, spacing / 2, Join::MITER)?;
    let within = within.get(..1).unwrap_or_default();
    let reach = apart - lean - 10 * NEAR..=apart + lean + 10 * NEAR;
    let ends: Vec<[Point2; 2]> = (laid.iter())
        .map(|line| [line[0], line[line.len() - 1]])
        .collect();
    let mut joined: Vec<Vec<Point2>> = Vec::new();
    for (index, turned) in edge_extrusion::chain_open(&ends) {
        let mut line = std::mem::take(&mut laid[index]);
        if turned {
            line.reverse();
        }
        if let Some(before) = joined.last_mut()
            && let (Some(&from), Some(&to)) = (before.last(), line.first())
            && reach.contains(&(from.x - to.x).abs())
            && (from.y - to.y).abs() <= 2 * apart
            && !within.is_empty()
            && edge_clip::lines_outside(&[vec![from, to]], within)?.is_empty()
        {
            before.append(&mut line);
            continue;
        }
        joined.push(line);
    }
    Ok(joined)
}

#[cfg(test)]
mod tests {
    use super::*;
    use edge_geom::{Polygon, UNITS_PER_MM};

    fn block(width: f64, height: f64) -> ExPolygon {
        let (x, y) = (width / 2.0, height / 2.0);
        ExPolygon {
            contour: Polygon {
                points: [(-x, -y), (x, -y), (x, y), (-x, y)]
                    .map(|(x, y)| Point2::from_mm(x, y))
                    .to_vec(),
            },
            holes: Vec::new(),
        }
    }

    #[test]
    fn every_other_line_leans_and_all_are_joined_by_straight_steps() {
        let spacing = 400_000;
        let made = lines(&block(20.0, 20.0), spacing, 0.2).unwrap();
        assert_eq!(made.len(), 1, "one path: {}", made.len());
        let points = &made[0];
        // Lines two millimetres apart, two points each and nothing between.
        assert_eq!(points.len(), 2 * 11);
        let across = |pair: &[Point2]| (pair[1].x - pair[0].x).abs() as f64 / UNITS_PER_MM;
        let leaning: Vec<bool> = (points.as_chunks::<2>().0.iter())
            .map(|line| across(line) > 1.0)
            .collect();
        assert!(leaning.windows(2).all(|two| two[0] != two[1]));
        // From the end of a line to the start of the next.
        for step in points[1..].as_chunks::<2>().0 {
            assert!((0.39..=3.61).contains(&across(step)), "{step:?}");
        }
    }

    #[test]
    fn lines_too_far_apart_are_not_joined() {
        // Two blocks' width of nothing in the middle.
        let mut area = block(20.0, 20.0);
        let mut hole = block(19.0, 12.0).contour;
        hole.points.reverse();
        area.holes.push(hole);
        let made = lines(&area, 400_000, 0.2).unwrap();
        assert!(made.len() > 1);
        let (low, high) = (-6_000_000 - 200_000, 6_000_000 + 200_000);
        for pair in made.iter().flat_map(|path| path.windows(2)) {
            let through = pair[0].y.min(pair[1].y) < low && pair[0].y.max(pair[1].y) > high;
            assert!(!through || pair[0].x.abs() > 9_000_000, "{pair:?}");
        }
    }
}
