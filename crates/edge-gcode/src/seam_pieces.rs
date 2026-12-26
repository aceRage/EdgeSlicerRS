//! The pieces an outer wall is laid in where the layer beneath does not hold
//! all of it up.
//!
//! The reference cuts such a wall in two sorts as it makes it: what rests on
//! the layer beneath grown by half the nozzle's width, and what hangs beyond
//! that (PerimeterGenerator.cpp `traverse_loops`, `detect_overhang_wall`).
//! The seams see the cuts: the wall starts at the first of the pieces that
//! rest, each piece is thinned by itself and so keeps its two ends, and an
//! end that two pieces share is a place for each of them. Which place comes
//! first is what decides between places as good as each other, and the ends
//! are often the only places along the straight side of a bridged opening.

use std::collections::HashMap;

use edge_clip::{ClipError, Join};
use edge_extrusion::ExtrusionLoop;
use edge_geom::{ExPolygon, Point2};

use crate::overhang::Below;

/// The layer beneath as walls are cut by it: grown, and measured from an
/// object's middle as its walls are, so that the cuts round as its do.
pub(crate) struct Beneath<'a> {
    regions: &'a [ExPolygon],
    bounds: Vec<[i64; 4]>,
    grown: HashMap<(usize, Point2, i64), Vec<ExPolygon>>,
}

impl<'a> Beneath<'a> {
    pub(crate) fn new(regions: &'a [ExPolygon]) -> Self {
        let bounds = (regions.iter())
            .map(|region| bounds(&region.contour.points))
            .collect();
        Self {
            regions,
            bounds,
            grown: HashMap::new(),
        }
    }

    /// The pieces of the closed line `around`, which comes back to its first
    /// point and is measured from `centre`, in the order they are laid in:
    /// those within `by` of the layer beneath and those beyond. One piece
    /// where nothing hangs out. Pieces that meet where the line starts are
    /// one if it is taken `whole`; walls of changing width are not
    /// (`clip_extrusion` puts nothing together again).
    pub(crate) fn pieces(
        &mut self,
        around: &[Point2],
        centre: Point2,
        by: i64,
        whole: bool,
    ) -> Result<Vec<Vec<Point2>>, ClipError> {
        let [left, low, right, high] = bounds(around);
        let mut near: Vec<ExPolygon> = Vec::new();
        // A mitred corner is out by up to three times the growth.
        let margin = 4 * by;
        for (index, region) in self.regions.iter().enumerate() {
            let [x0, y0, x1, y1] = self.bounds[index];
            if x0 - centre.x > right + margin
                || x1 - centre.x < left - margin
                || y0 - centre.y > high + margin
                || y1 - centre.y < low - margin
            {
                continue;
            }
            let grown = match self.grown.entry((index, centre, by)) {
                std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
                std::collections::hash_map::Entry::Vacant(entry) => {
                    let mut region = region.clone();
                    for ring in std::iter::once(&mut region.contour).chain(&mut region.holes) {
                        for point in &mut ring.points {
                            *point = Point2 {
                                x: point.x - centre.x,
                                y: point.y - centre.y,
                            };
                        }
                    }
                    entry.insert(edge_clip::offset(&[region], by, Join::MITER)?)
                }
            };
            near.extend_from_slice(grown);
        }
        let line = [around.to_vec()];
        let joined = |mut pieces: Vec<Vec<Point2>>| match whole {
            true => joined(pieces),
            false => {
                pieces.retain(|piece| piece.len() >= 2);
                pieces
            }
        };
        let resting = joined(edge_clip::clip_lines(&line, &near)?);
        let hanging = joined(edge_clip::lines_outside(&line, &near)?);
        Ok(in_turn(resting.into_iter().chain(hanging).collect()))
    }
}

/// The pieces of the closed wall `around`, each cut again where the wall's
/// width changes by more than the generator lets one path change, and by the
/// steps a single side changes in (`extrusion_paths_append`,
/// `thick_polyline_to_multi_path`). `widths` are the wall's at each point of
/// `around`. The widths are gone along the way the generator laid the wall,
/// which is `backwards` from the way the pieces run.
pub(crate) fn by_width(
    pieces: Vec<Vec<Point2>>,
    around: &[Point2],
    widths: &[i64],
    backwards: bool,
    wall: &ExtrusionLoop,
) -> Vec<Vec<Point2>> {
    let known: HashMap<Point2, i64> = around.iter().copied().zip(widths.iter().copied()).collect();
    // A place the wall was cut at is as wide as its side is there.
    let wide = |at: Point2| -> f64 {
        if let Some(&width) = known.get(&at) {
            return width as f64;
        }
        let sides = around.windows(2).zip(widths.windows(2));
        let nearest = sides.map(|(side, widths)| {
            let (x, y) = (
                (side[1].x - side[0].x) as f64,
                (side[1].y - side[0].y) as f64,
            );
            let (dx, dy) = ((at.x - side[0].x) as f64, (at.y - side[0].y) as f64);
            let long = x * x + y * y;
            let along = if long > 0.0 {
                ((x * dx + y * dy) / long).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let off = (dx - along * x).hypot(dy - along * y);
            let width = widths[0] as f64 + along * (widths[1] - widths[0]) as f64;
            (off, width)
        });
        nearest
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map_or(0.0, |(_, width)| width)
    };
    let mut cut = Vec::with_capacity(pieces.len());
    for mut piece in pieces {
        if backwards {
            piece.reverse();
        }
        let line = edge_medial::ThickPolyline {
            widths: (piece.windows(2))
                .flat_map(|side| [wide(side[0]), wide(side[1])])
                .collect(),
            points: piece,
            open_ends: (true, true),
        };
        let mut parts: Vec<Vec<Point2>> = edge_medial::varying_width(&line, wall.role, &wall.flow)
            .into_iter()
            .map(|path| path.points)
            .collect();
        if backwards {
            parts.reverse();
            parts.iter_mut().for_each(|part| part.reverse());
        }
        cut.extend(parts);
    }
    cut
}

/// Whether the whole of the line `around`, measured from `centre`, is nearer
/// than `by` mm to the layer beneath, or as good as: no line that hangs out
/// anywhere is taken to rest.
pub(crate) fn rests(around: &[Point2], centre: Point2, below: &Below, by: f64) -> bool {
    /// The shortest step worth looking along a line in, in mm: where the
    /// line comes nearer than this to hanging out it is cut to find out.
    const STEP: f64 = 0.02;
    let mm = |at: Point2| {
        (
            (at.x + centre.x) as f64 * 1e-6,
            (at.y + centre.y) as f64 * 1e-6,
        )
    };
    // How much further along the line is known to rest: a place is no
    // further from the layer beneath than another is, and it from that one.
    let mut held = 0.0;
    for pair in around.windows(2) {
        let (a, b) = (mm(pair[0]), mm(pair[1]));
        let long = (b.0 - a.0).hypot(b.1 - a.1);
        let mut gone = 0.0;
        while gone + held <= long {
            gone += held;
            let part = if long > 0.0 { gone / long } else { 0.0 };
            let (x, y) = (a.0 + part * (b.0 - a.0), a.1 + part * (b.1 - a.1));
            held = by - below.distance(x, y);
            if held < STEP {
                return false;
            }
        }
        held -= long - gone;
    }
    true
}

/// The least and the greatest x and y of `points`, as x, y, x, y.
fn bounds(points: &[Point2]) -> [i64; 4] {
    points.iter().fold(
        [i64::MAX, i64::MAX, i64::MIN, i64::MIN],
        |[left, low, right, high], point| {
            [
                left.min(point.x),
                low.min(point.y),
                right.max(point.x),
                high.max(point.y),
            ]
        },
    )
}

/// Pieces cut only because the line starts inside them, put together again
/// (ClipperUtils.cpp `_clipper_pl_recombine`).
fn joined(mut lines: Vec<Vec<Point2>>) -> Vec<Vec<Point2>> {
    lines.retain(|line| line.len() >= 2);
    let mut at = 0;
    while at < lines.len() {
        let mut other = at + 1;
        while other < lines.len() {
            let ends = |line: &Vec<Point2>| (line[0], line[line.len() - 1]);
            let ((first, last), (start, end)) = (ends(&lines[at]), ends(&lines[other]));
            if last == start || (last == end && first != end && first != start) {
                let mut more = lines.remove(other);
                if last != start {
                    more.reverse();
                }
                lines[at].extend_from_slice(&more[1..]);
            } else if first == end || first == start {
                let mut more = lines.remove(other);
                if first != end {
                    more.reverse();
                }
                more.pop();
                more.append(&mut lines[at]);
                lines[at] = more;
            } else {
                other += 1;
            }
        }
        at += 1;
    }
    lines
}

/// The pieces of one closed line in the order they come in round it, from
/// the first of them on, counter-clockwise (ShortestPath.cpp
/// `chain_and_reorder_closed_loop_paths`, then SeamPlacer.cpp, which turns
/// every wall that way round about its first point).
fn in_turn(mut pieces: Vec<Vec<Point2>>) -> Vec<Vec<Point2>> {
    let mut turn: Vec<Vec<Point2>> = Vec::with_capacity(pieces.len());
    if pieces.is_empty() {
        return turn;
    }
    turn.push(pieces.remove(0));
    while !pieces.is_empty() {
        let last = &turn[turn.len() - 1];
        let end = last[last.len() - 1];
        let away = |at: Point2| {
            let (x, y) = ((at.x - end.x) as f64, (at.y - end.y) as f64);
            x * x + y * y
        };
        // The next begins where this one ends; should rounding have left
        // them apart, it is the one that begins nearest.
        let ends = (pieces.iter().enumerate()).flat_map(|(at, piece)| {
            [
                (away(piece[0]), at, false),
                (away(piece[piece.len() - 1]), at, true),
            ]
        });
        let Some((_, next, turned)) = ends.min_by(|a, b| a.0.total_cmp(&b.0)) else {
            break;
        };
        let mut piece = pieces.remove(next);
        if turned {
            piece.reverse();
        }
        turn.push(piece);
    }
    let twice_area: i128 = (turn.iter().flat_map(|piece| piece.windows(2)))
        .map(|pair| {
            i128::from(pair[0].x) * i128::from(pair[1].y)
                - i128::from(pair[1].x) * i128::from(pair[0].y)
        })
        .sum();
    if twice_area < 0 {
        turn.reverse();
        for piece in &mut turn {
            piece.reverse();
        }
    }
    turn
}

#[cfg(test)]
mod tests {
    use edge_extrusion::{Flow, Role};
    use edge_geom::Polygon;

    use super::*;

    fn at(x: f64, y: f64) -> Point2 {
        Point2::from_mm(x, y)
    }

    fn block(x0: f64, y0: f64, x1: f64, y1: f64) -> ExPolygon {
        ExPolygon {
            contour: Polygon {
                points: vec![at(x0, y0), at(x1, y0), at(x1, y1), at(x0, y1)],
            },
            holes: Vec::new(),
        }
    }

    /// A square of ten, closed, begun at its lower left corner.
    fn square() -> Vec<Point2> {
        vec![
            at(0.0, 0.0),
            at(10.0, 0.0),
            at(10.0, 10.0),
            at(0.0, 10.0),
            at(0.0, 0.0),
        ]
    }

    #[test]
    fn a_wall_over_a_gap_is_what_rests_and_what_hangs_out() {
        // The layer beneath reaches to 5 across; with a fifth more, the wall
        // rests as far as 5.2. It is all measured from (3, 4).
        let below = [block(3.0, 4.0, 8.0, 14.0)];
        let mut beneath = Beneath::new(&below);
        let pieces = beneath
            .pieces(&square(), at(3.0, 4.0), 200_000, true)
            .unwrap();
        assert_eq!(pieces.len(), 2);
        let ends = |piece: &[Point2]| (piece[0], piece[piece.len() - 1]);
        let (rests, hangs) = (ends(&pieces[0]), ends(&pieces[1]));
        assert!(pieces[0].contains(&at(0.0, 0.0)));
        assert!(pieces[1].contains(&at(10.0, 10.0)));
        assert_eq!(rests, (at(5.2, 10.0), at(5.2, 0.0)));
        assert_eq!(hangs, (at(5.2, 0.0), at(5.2, 10.0)));
        // Not put together where the wall is begun, there are three.
        let pieces = beneath
            .pieces(&square(), at(3.0, 4.0), 200_000, false)
            .unwrap();
        assert_eq!(pieces.len(), 3);
        // Nothing hangs out over all of it.
        let whole = [block(0.0, 0.0, 20.0, 20.0)];
        let pieces = Beneath::new(&whole)
            .pieces(&square(), at(3.0, 4.0), 200_000, true)
            .unwrap();
        assert_eq!(pieces.len(), 1);
    }

    #[test]
    fn a_wall_that_grows_wider_is_cut_where_it_does() {
        let flow = Flow::new(0.4, 0.2, 0.4).unwrap();
        let around = square();
        let wall = ExtrusionLoop {
            polygon: Polygon {
                points: around[..4].to_vec(),
            },
            role: Role::ExternalPerimeter,
            is_hole: false,
            depth: 0,
            flow,
            widths: Vec::new(),
            clockwise: false,
            circle_compensation: false,
            no_seam_gap: false,
            brick: Default::default(),
            starts: Default::default(),
        };
        let same = [400_000; 5];
        let whole = by_width(vec![around.clone()], &around, &same, false, &wall);
        assert_eq!(whole, vec![around.clone()]);
        // Two tenths wider at the corner across: the sides to it and from it
        // go up and down in four steps of a twentieth each.
        let wider = [400_000, 400_000, 600_000, 400_000, 400_000];
        let cut = by_width(vec![around.clone()], &around, &wider, false, &wall);
        assert_eq!(cut.len(), 9);
        assert_eq!(cut[1], [at(10.0, 0.0), at(10.0, 2.5)]);
        assert_eq!(cut[5], [at(10.0, 10.0), at(7.5, 10.0)]);
        for pair in cut.windows(2) {
            assert_eq!(pair[0].last(), pair[1].first());
        }
        assert_eq!(
            (cut[0][0], cut[cut.len() - 1].last()),
            (around[0], around.last())
        );
        // The same places the other way about.
        let back = by_width(vec![around.clone()], &around, &wider, true, &wall);
        assert_eq!(back.len(), cut.len());
    }
}
