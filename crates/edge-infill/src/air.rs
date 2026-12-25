//! What a bridge over air is laid as, by what holds it (`bridge_pattern`,
//! `cantilever_bridge_pattern`; Fill.cpp `bridge_pattern`, `bridge_hold`).

use std::sync::Arc;

use edge_clip::{Join, clip_lines, difference, offset, opening};
use edge_extrusion::Flow;
use edge_geom::{ExPolygon, Point2, convex_hull, scaled, unscaled};

use crate::surfaces::least_ends;
use crate::wave::{outlines, shortened};
use crate::{FillError, Follow, LoopOrder};

/// How the lines of a bridge over air run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AirPattern {
    /// Straight, to and fro.
    #[default]
    Lines,
    /// Straight, each by itself and all the same way.
    OneWay,
    /// Along the bridge's outline.
    Loops(Follow),
    /// Spreading from where the bridge is held, each line held by the one
    /// before it (`wave.rs`); joined to and fro where `zig_zag`.
    Waves { zig_zag: bool },
}

impl AirPattern {
    fn waves(self) -> bool {
        matches!(self, AirPattern::Waves { .. })
    }
}

/// The settings of bridges over air, and the layer they lie over.
#[derive(Clone, Debug, PartialEq)]
pub struct AirBridges {
    /// The pattern of a bridge held on two sides or more, and of one held
    /// on one alone.
    pub held: AirPattern,
    pub cantilever: AirPattern,
    /// The order loops are laid in.
    pub order: LoopOrder,
    /// A line of the waves, and how far apart they are at full density.
    pub wave: Flow,
    pub wave_spacing: f64,
    /// How wide the walls are, in mm: how far a bridge may lie from the edge
    /// of the layer it is held by.
    pub walls: f64,
    /// The slices of the layer below; none on the object's first.
    pub below: Option<Arc<Vec<ExPolygon>>>,
}

/// What holds a bridge over the layer below.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hold {
    /// It lies on it.
    Everywhere,
    BothSides,
    OneSide,
}

impl AirBridges {
    /// Whether how a bridge is laid hangs on the layer below it.
    pub fn asks_below(&self) -> bool {
        self.held != AirPattern::Lines || self.cantilever != AirPattern::Lines
    }

    /// The pattern of the bridge over `area`.
    pub(crate) fn pattern(&self, area: &ExPolygon) -> Result<AirPattern, FillError> {
        let Some(below) = &self.below else {
            return Ok(self.held);
        };
        if self.held == self.cantilever && !self.held.waves() {
            return Ok(self.held);
        }
        Ok(match hold(area, below, self.walls)? {
            Hold::OneSide => self.cantilever,
            Hold::BothSides => self.held,
            // Waves are too thick for a bridge that lies on another.
            Hold::Everywhere if self.held.waves() => AirPattern::Lines,
            Hold::Everywhere => self.held,
        })
    }
}

fn area_of(regions: &[ExPolygon]) -> f64 {
    regions.iter().map(ExPolygon::area_mm2).sum()
}

fn hold(bridge: &ExPolygon, below: &[ExPolygon], walls: f64) -> Result<Hold, FillError> {
    let whole = std::slice::from_ref(bridge);
    let reach = 0.5;
    let near = offset(whole, scaled(walls + reach), Join::MITER)?;
    let lower = edge_clip::intersection_near(below, &near, scaled(1.0))?;
    let hanging = opening(&difference(whole, &lower)?, scaled(0.05), Join::MITER)?;
    if area_of(&hanging) < 0.05 * bridge.area_mm2() {
        return Ok(Hold::Everywhere);
    }
    let touching = offset(&lower, scaled(0.1), Join::MITER)?;
    let below_walls = offset(&lower, scaled(walls), Join::MITER)?;
    // Out of reach of lines between two supports, and the ends in the air of
    // lines in the best direction, in mm² and mm.
    let (mut out_of_reach, mut open_ends, mut outline) = (0.0, 0.0, 0.0);
    for piece in &hanging {
        let piece = std::slice::from_ref(piece);
        let edges = outlines(piece);
        let mut held: Vec<Vec<Point2>> = Vec::new();
        for edge in edges.chunks(1) {
            let before = held.len();
            held.extend(clip_lines(edge, &touching)?);
            // A thin wall may end below the walls beside the bridge. Its
            // ends do not hold the edges past them.
            for part in clip_lines(edge, &below_walls)? {
                let cut = scaled(walls) as f64;
                let mut part = shortened(part, cut);
                part.reverse();
                let part = shortened(part, cut);
                if part.len() >= 2 {
                    held.push(part);
                }
            }
            // The outline, or a hole, that nothing holds.
            if held.len() == before {
                return Ok(Hold::OneSide);
            }
        }
        let anchors = edge_clip::thicken(held.iter().map(Vec::as_slice), scaled(0.1))?;
        let corners = anchors.iter().flat_map(|one| one.contour.points.clone());
        let hull = ExPolygon {
            contour: convex_hull(corners),
            holes: Vec::new(),
        };
        let reached = offset(&[hull], scaled(reach), Join::MITER)?;
        out_of_reach += area_of(&difference(piece, &reached)?);
        let loose: Vec<(f64, f64)> = (edge_clip::lines_outside(&edges, &anchors)?.iter())
            .flat_map(|line| line.windows(2))
            .map(|pair| {
                let along = |of: fn(&Point2) -> i64| unscaled(of(&pair[1]) - of(&pair[0]));
                (along(|p| p.x), along(|p| p.y))
            })
            .collect();
        open_ends += least_ends(&loose).map_or(0.0, |(_, open)| open);
        outline += (piece.iter().flat_map(ExPolygon::rings))
            .map(edge_geom::Polygon::perimeter_mm)
            .sum::<f64>();
    }
    let one = out_of_reach >= 0.2 * area_of(&hanging) || open_ends >= 0.2 * outline;
    Ok(if one { Hold::OneSide } else { Hold::BothSides })
}

/// Where the loops of a bridge begin: at the corner nearest the way on, of
/// those that lie as near the layer below as any (FillConcentric.cpp
/// `BridgeLoopStart`).
#[derive(Clone, Debug)]
pub(crate) struct LoopStart {
    below: Vec<ExPolygon>,
    /// How much further from it a corner may lie, in units.
    slack: f64,
}

impl LoopStart {
    /// For the loops over `area`, `spacing` units apart; none with nothing
    /// near it below.
    pub(crate) fn new(
        area: &ExPolygon,
        below: &[ExPolygon],
        spacing: i64,
    ) -> Result<Option<Self>, FillError> {
        let near = offset(std::slice::from_ref(area), scaled(5.0), Join::MITER)?;
        let below = edge_clip::intersection_near(below, &near, scaled(1.0))?;
        Ok((!below.is_empty()).then_some(Self {
            below,
            slack: 0.5 * spacing as f64,
        }))
    }

    /// How far `point` is from the layer below, in units; 0 over it.
    fn away(&self, point: Point2) -> f64 {
        if (self.below.iter()).any(|one| over(one, point)) {
            return 0.0;
        }
        let from = |a: Point2, b: Point2| {
            let (dx, dy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
            let (px, py) = ((point.x - a.x) as f64, (point.y - a.y) as f64);
            let long = dx * dx + dy * dy;
            let along = if long > 0.0 {
                ((px * dx + py * dy) / long).clamp(0.0, 1.0)
            } else {
                0.0
            };
            (px - along * dx).hypot(py - along * dy)
        };
        (self.below.iter().flat_map(ExPolygon::rings))
            .flat_map(|ring| {
                let points = &ring.points;
                (0..points.len()).map(|at| from(points[at], points[(at + 1) % points.len()]))
            })
            .fold(f64::INFINITY, f64::min)
    }

    /// Which of a loop's `corners` it begins at, `to` where the nozzle is.
    pub(crate) fn corner(&self, corners: &[Point2], to: Point2) -> usize {
        let away: Vec<f64> = corners.iter().map(|corner| self.away(*corner)).collect();
        let most = away.iter().copied().fold(f64::INFINITY, f64::min) + self.slack;
        let far = |at: usize| {
            let (dx, dy) = (corners[at].x - to.x, corners[at].y - to.y);
            (dx as f64).hypot(dy as f64)
        };
        (0..corners.len())
            .filter(|&at| away[at] <= most)
            .min_by(|&a, &b| far(a).total_cmp(&far(b)))
            .unwrap_or(0)
    }
}

fn over(one: &ExPolygon, point: Point2) -> bool {
    crate::concentric::holds(&one.contour, point)
        && !(one.holes.iter()).any(|hole| crate::concentric::holds(hole, point))
}

/// Lines laid row by row that ran to and fro, all turned to run against
/// `angle`, each row from its near end; or along it where more of them
/// would then end on `below` than start on it
/// (FillRectilinear.cpp `polylines_from_global_sweep`, `one_way`).
pub(crate) fn one_way(
    lines: Vec<Vec<Point2>>,
    angle: f64,
    below: Option<&[ExPolygon]>,
) -> Vec<Vec<Point2>> {
    let (sin, cos) = angle.sin_cos();
    let along = |p: Point2| -(p.x as f64 * cos + p.y as f64 * sin);
    let across = |p: Point2| p.y as f64 * cos - p.x as f64 * sin;
    let mut rows: Vec<Vec<Vec<Point2>>> = Vec::new();
    for mut line in lines.into_iter().filter(|line| line.len() >= 2) {
        if along(line[0]) > along(line[line.len() - 1]) {
            line.reverse();
        }
        // A row is a line's spacing from the next, far more than a micron.
        match rows.last_mut() {
            Some(row) if (across(row[0][0]) - across(line[0])).abs() < 1000.0 => row.push(line),
            _ => rows.push(vec![line]),
        }
    }
    for row in &mut rows {
        row.sort_by(|a, b| along(a[0]).total_cmp(&along(b[0])));
    }
    let mut lines: Vec<Vec<Point2>> = rows.into_iter().flatten().collect();
    if let Some(below) = below {
        let held = |point: Point2| i32::from(below.iter().any(|one| over(one, point)));
        let more: i32 = lines
            .iter()
            .map(|line| held(line[0]) - held(line[line.len() - 1]))
            .sum();
        if more < 0 {
            lines.iter_mut().for_each(|line| line.reverse());
        }
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use edge_geom::Polygon;

    fn block(x: [f64; 2], y: [f64; 2]) -> ExPolygon {
        ExPolygon {
            contour: Polygon {
                points: [(x[0], y[0]), (x[1], y[0]), (x[1], y[1]), (x[0], y[1])]
                    .map(|(x, y)| Point2::from_mm(x, y))
                    .to_vec(),
            },
            holes: Vec::new(),
        }
    }

    #[test]
    fn a_bridge_is_held_by_what_it_touches() {
        let bridge = block([0.0, 20.0], [0.0, 10.0]);
        let (left, right) = (
            block([-10.0, 0.5], [-1.0, 11.0]),
            block([19.5, 30.0], [-1.0, 11.0]),
        );
        let of = |below: &[ExPolygon]| hold(&bridge, below, 0.8).unwrap();
        assert_eq!(of(&[left.clone(), right]), Hold::BothSides);
        assert_eq!(of(&[left]), Hold::OneSide);
        assert_eq!(of(&[]), Hold::OneSide);
        assert_eq!(of(&[block([-1.0, 21.0], [-1.0, 11.0])]), Hold::Everywhere);
    }

    #[test]
    fn a_bridges_loop_begins_over_what_holds_it() {
        let area = block([0.0, 20.0], [0.0, 10.0]);
        let held = [block([-10.0, 0.5], [-1.0, 11.0])];
        let start = LoopStart::new(&area, &held, 400_000).unwrap().unwrap();
        let corners = &area.contour.points;
        // The nozzle is at the far side; the loop begins at the near one of
        // the two corners that are held.
        assert_eq!(start.corner(corners, Point2::from_mm(20.0, 10.0)), 3);
        assert_eq!(start.corner(corners, Point2::from_mm(20.0, 0.0)), 0);
        let nothing = LoopStart::new(&area, &[], 400_000).unwrap();
        assert!(nothing.is_none());
    }

    #[test]
    fn lines_one_way_start_where_the_bridge_is_held() {
        let line = |x: [f64; 2], y: f64| vec![Point2::from_mm(x[0], y), Point2::from_mm(x[1], y)];
        let lines = vec![
            line([0.0, 4.0], 0.0),
            line([6.0, 9.0], 0.0),
            line([9.0, 6.0], 1.0),
            line([4.0, 0.0], 1.0),
        ];
        let forth = one_way(lines.clone(), std::f64::consts::PI, None);
        assert_eq!(forth[2], line([0.0, 4.0], 1.0));
        assert_eq!(forth[3], line([6.0, 9.0], 1.0));
        let right = [block([8.0, 12.0], [-1.0, 2.0])];
        let back = one_way(lines, std::f64::consts::PI, Some(&right));
        assert!(back.iter().all(|line| line[0].x > line[1].x));
    }
}
