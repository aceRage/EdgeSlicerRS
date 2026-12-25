//! Walls taken off an area they were generated over (Layer.cpp
//! `remove_extrusions_over`): what a bridge's walls lose where the bridge
//! runs on into a region beside it, and the inner walls over a top or
//! bottom surface that keeps only its outer one.

use edge_arachne::{ExtrusionLine, Junction, VariableWidthLines};
use edge_clip::{ClipError, Join};
use edge_extrusion::{ExtrusionPath, Flow};
use edge_geom::{Coord, ExPolygon, Point2};
use edge_medial::ThickPolyline;

use crate::{ExtrusionLoop, Perimeters};

/// Lengths closer than this, in scaled units, are the same.
const SAME: f64 = 100.0;

/// A point of a wall with the wall's width at it.
type Spot = (Point2, f64);

/// The order an island's walls are laid in (`wall_sequence`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WallSequence {
    InnerOuter,
    OuterInner,
    /// The outer wall between the first inner wall, laid last, and those
    /// behind it.
    InnerOuterInner,
}

impl WallSequence {
    /// Any other text is inner wall first; the writer notes it.
    pub fn named(text: Option<&str>) -> Self {
        match text {
            Some("outer wall/inner wall") => Self::OuterInner,
            Some("inner-outer-inner wall") => Self::InnerOuterInner,
            _ => Self::InnerOuter,
        }
    }

    /// When a wall with `depth` walls between it and the surface has its
    /// turn; the lowest goes first.
    fn turn(self, depth: usize) -> usize {
        match (self, depth) {
            (Self::InnerOuter, _) => usize::MAX - depth,
            (Self::OuterInner, _) => depth,
            (Self::InnerOuterInner, 0) => usize::MAX - 1,
            (Self::InnerOuterInner, 1) => usize::MAX,
            (Self::InnerOuterInner, _) => usize::MAX - depth,
        }
    }
}

impl Perimeters {
    /// Takes the parts of the walls and the gap lines that lie over
    /// `area` away. A loop the edge of `area` crosses is left as the lines
    /// that lie outside, among the walls that are not loops
    /// ([`Perimeters::gap_fill`]), the one through its first point in one
    /// piece. What is left of a line shorter than the line is wide would
    /// only leave a blob, and goes too. The area for infill stays as it
    /// is. The lines come in the order of `sequence`, for the writer lays
    /// lines that are not loops as they are given, kind by kind: an outer
    /// wall over air has its inner wall to hold on to. The lines between
    /// walls come after them.
    pub fn remove_over(
        &mut self,
        area: &[ExPolygon],
        sequence: WallSequence,
    ) -> Result<(), ClipError> {
        if area.is_empty() {
            return Ok(());
        }
        let mut open = Vec::new();
        let mut loops = Vec::with_capacity(self.loops.len());
        let mut islands = Vec::with_capacity(self.islands.len());
        let mut walls = std::mem::take(&mut self.loops).into_iter();
        for island in &self.islands {
            let first = loops.len();
            for wall in walls.by_ref().take(island.len()) {
                match runs_of_loop(&wall, area)? {
                    None => loops.push(wall),
                    Some(runs) => {
                        open.extend((runs.into_iter()).map(|run| (wall.depth, laid(&run, &wall))))
                    }
                }
            }
            if loops.len() > first {
                islands.push(first..loops.len());
            }
        }
        (self.loops, self.islands) = (loops, islands);
        open.sort_by_key(|(depth, _)| sequence.turn(*depth));
        let between = lines_left(&self.gap_fill, area)?;
        self.gap_fill = (open.into_iter().flat_map(|(_, lines)| lines))
            .chain(between)
            .collect();
        self.over_air = lines_left(&self.over_air, area)?;
        Ok(())
    }
}

/// What becomes of the ground of classic walls taken off a surface.
#[derive(Default)]
pub(crate) struct Cut {
    /// What the walls that only graze the surface cover, kept whole.
    pub kept: Vec<ExPolygon>,
    /// What the walls taken off covered outside the surface.
    pub freed: Vec<ExPolygon>,
}

/// How much of `line` runs over `area`. The points alone don't tell: a
/// wall can cross a surface between two of them (`over_top_length`).
fn length_over(line: &[Point2], area: &[ExPolygon]) -> Result<f64, ClipError> {
    let over = edge_clip::clip_lines(std::slice::from_ref(&line.to_vec()), area)?;
    Ok(over.iter().map(|piece| length(piece)).sum())
}

/// Takes the inner walls that run over `area`, surfaces that keep only
/// their outer wall, off `loops` from `first` on. A classic wall is kept or
/// taken off whole: one with less than two of its widths over the area is
/// kept, and the fill goes round it (PerimeterGenerator.cpp
/// `process_classic`, `reduce_over_top`).
pub(crate) fn drop_loops_over(
    loops: &mut Vec<ExtrusionLoop>,
    first: usize,
    area: &[ExPolygon],
    inner: &Flow,
) -> Result<Cut, ClipError> {
    let half = inner.scaled_spacing() / 2;
    let grazing = 2.0 * inner.scaled_width() as f64;
    let band = |wall: &ExtrusionLoop| {
        let mut contour = wall.polygon.clone();
        if !contour.is_ccw() {
            contour.points.reverse();
        }
        let middle = [ExPolygon {
            contour,
            holes: Vec::new(),
        }];
        edge_clip::difference(
            &edge_clip::offset(&middle, half, Join::MITER)?,
            &edge_clip::offset(&middle, -half, Join::MITER)?,
        )
    };
    let mut cut = Cut::default();
    let mut left = Vec::with_capacity(loops.len() - first);
    for wall in loops.drain(first..) {
        if wall.depth == 0 {
            left.push(wall);
            continue;
        }
        let mut round = wall.polygon.points.clone();
        round.extend(round.first().copied());
        let over = length_over(&round, area)?;
        if over <= 0.0 {
            left.push(wall);
        } else if over < length(&round) - SAME && over < grazing {
            cut.kept.extend(band(&wall)?);
            left.push(wall);
        } else {
            cut.freed.extend(band(&wall)?);
        }
    }
    loops.extend(left);
    if !cut.freed.is_empty() {
        // Rounding leaves hairlines between the bands of walls side by
        // side, which would split the fill.
        let bands = edge_clip::offset(&cut.freed, crate::SAFETY_OFFSET, Join::MITER)?;
        cut.freed = edge_clip::difference(&bands, area)?;
    }
    Ok(cut)
}

/// Cuts the parts that run over `area` out of walls of changing width
/// `width` wide, the cut half a width clear of the area for the line's
/// round end. A wall that would lose less than two widths is kept whole,
/// and what such walls cover is returned for the fill to go round; a piece
/// shorter than a width goes too (`clip_inner_walls_over_top`).
pub(crate) fn cut_lines_over(
    walls: &mut [VariableWidthLines],
    area: &[ExPolygon],
    width: Coord,
) -> Result<Vec<ExPolygon>, ClipError> {
    let mut covered = Vec::new();
    let clear = edge_clip::offset(area, width / 2, Join::MITER)?;
    for depth in walls {
        let mut left = Vec::with_capacity(depth.len());
        for wall in std::mem::take(depth) {
            let points: Vec<Point2> = wall.junctions.iter().map(|at| at.p).collect();
            let over = length_over(&points, area)?;
            if over <= 0.0 {
                left.push(wall);
                continue;
            }
            let whole = length(&points);
            if over >= whole - SAME {
                continue;
            }
            let line: Vec<Spot> = (wall.junctions.iter())
                .map(|at| (at.p, at.w as f64))
                .collect();
            let runs = runs_outside(&line, &clear)?.map(joined);
            let kept: f64 = runs.as_ref().map_or(whole, |runs| {
                runs.iter()
                    .flat_map(|run| run.windows(2))
                    .map(|pair| distance(pair[0].0, pair[1].0))
                    .sum()
            });
            let Some(runs) = runs.filter(|_| whole - kept >= 2.0 * width as f64) else {
                let widest = (wall.junctions.iter()).map(|at| at.w).max().unwrap_or(0);
                covered.extend(edge_clip::thicken([points.as_slice()], widest / 2)?);
                left.push(wall);
                continue;
            };
            for run in runs {
                let mut piece = ExtrusionLine::new(wall.inset_idx, wall.is_odd);
                piece.junctions = (run.into_iter())
                    .map(|(p, w)| Junction {
                        p,
                        w: w as Coord,
                        perimeter_index: wall.inset_idx,
                    })
                    .collect();
                let points: Vec<Point2> = piece.junctions.iter().map(|at| at.p).collect();
                if points.len() >= 2 && length(&points) >= width as f64 {
                    left.push(piece);
                }
            }
        }
        *depth = left;
    }
    edge_clip::union_ex(&covered)
}

/// A loop cut away from its start runs on from its last run into its
/// first one.
fn joined(mut runs: Vec<Vec<Spot>>) -> Vec<Vec<Spot>> {
    if runs.len() > 1
        && let (Some(first), Some(last)) = (runs.first(), runs.last())
        && first.first().map(|spot| spot.0) == last.last().map(|spot| spot.0)
    {
        let first = runs.remove(0);
        if let Some(last) = runs.last_mut() {
            last.extend(first.into_iter().skip(1));
        }
    }
    runs
}

fn distance(a: Point2, b: Point2) -> f64 {
    ((b.x - a.x) as f64).hypot((b.y - a.y) as f64)
}

fn length(points: &[Point2]) -> f64 {
    points
        .windows(2)
        .map(|pair| distance(pair[0], pair[1]))
        .sum()
}

/// The runs of `line` outside `area`, in its own order and direction, or
/// none where `area` takes nothing of it (Layer.cpp `runs_outside`). The
/// clipping library keeps neither, so a line that is cut is cut segment by
/// segment.
fn runs_outside(line: &[Spot], area: &[ExPolygon]) -> Result<Option<Vec<Vec<Spot>>>, ClipError> {
    let points: Vec<Point2> = line.iter().map(|spot| spot.0).collect();
    let whole = edge_clip::lines_outside(std::slice::from_ref(&points), area)?;
    if whole.is_empty() {
        return Ok(Some(Vec::new()));
    }
    let kept: f64 = whole.iter().map(|piece| length(piece)).sum();
    if (kept - length(&points)).abs() < SAME {
        return Ok(None);
    }
    let mut runs: Vec<Vec<Spot>> = Vec::new();
    for pair in line.windows(2) {
        let ((a, from), (b, to)) = (pair[0], pair[1]);
        let whole = distance(a, b);
        if whole == 0.0 {
            continue;
        }
        let along = |p: Point2| {
            ((p.x - a.x) as f64 * (b.x - a.x) as f64 + (p.y - a.y) as f64 * (b.y - a.y) as f64)
                / (whole * whole)
        };
        let mut pieces: Vec<(f64, f64, Point2, Point2)> = Vec::new();
        for piece in edge_clip::lines_outside(&[vec![a, b]], area)? {
            let (Some(&first), Some(&last)) = (piece.first(), piece.last()) else {
                continue;
            };
            let (start, end) = (along(first), along(last));
            pieces.push(if start <= end {
                (start, end, first, last)
            } else {
                (end, start, last, first)
            });
        }
        pieces.sort_by(|a, b| a.0.total_cmp(&b.0));
        let width = |at: f64| from + (to - from) * at.clamp(0.0, 1.0);
        for (start, end, first, last) in pieces {
            match runs.last_mut() {
                Some(run) if run.last().is_some_and(|spot| spot.0 == first) => {
                    run.push((last, width(end)));
                }
                _ => runs.push(vec![(first, width(start)), (last, width(end))]),
            }
        }
    }
    Ok(Some(runs))
}

/// What of a loop lies outside `area`, or none where that is all of it.
fn runs_of_loop(
    wall: &ExtrusionLoop,
    area: &[ExPolygon],
) -> Result<Option<Vec<Vec<Spot>>>, ClipError> {
    let points = &wall.polygon.points;
    let width = |at: usize| match wall.widths.get(at) {
        Some(width) => *width as f64,
        None => wall.flow.scaled_width() as f64,
    };
    let round: Vec<Spot> = (0..=points.len())
        .map(|at| at % points.len().max(1))
        .filter_map(|at| points.get(at).map(|point| (*point, width(at))))
        .collect();
    Ok(runs_outside(&round, area)?.map(joined))
}

/// One run of a cut loop as it is laid; nothing for a stub.
fn laid(run: &[Spot], wall: &ExtrusionLoop) -> Vec<ExtrusionPath> {
    let points: Vec<Point2> = run.iter().map(|spot| spot.0).collect();
    let first = run.first().map_or(0.0, |spot| spot.1);
    if length(&points) <= first {
        return Vec::new();
    }
    if wall.widths.is_empty() {
        return vec![ExtrusionPath {
            points,
            role: wall.role,
            flow: wall.flow,
            in_turn: false,
            part: 0,
        }];
    }
    let line = ThickPolyline {
        points,
        widths: run
            .windows(2)
            .flat_map(|pair| [pair[0].1, pair[1].1])
            .collect(),
        open_ends: (true, true),
    };
    edge_medial::varying_width(&line, wall.role, &wall.flow)
}

/// What of `paths` lies outside `area`. Paths that go on from one another
/// are one line of changing width: a run of it is judged as a whole.
fn lines_left(
    paths: &[ExtrusionPath],
    area: &[ExPolygon],
) -> Result<Vec<ExtrusionPath>, ClipError> {
    let mut left = Vec::with_capacity(paths.len());
    let goes_on = |a: &ExtrusionPath, b: &ExtrusionPath| {
        a.role == b.role && a.points.last().is_some() && a.points.last() == b.points.first()
    };
    for line in paths.chunk_by(goes_on) {
        let mut cut = false;
        let mut runs: Vec<Vec<ExtrusionPath>> = Vec::new();
        for path in line {
            let spots: Vec<Spot> = path.points.iter().map(|point| (*point, 0.0)).collect();
            let pieces = match runs_outside(&spots, area)? {
                None => vec![path.points.clone()],
                Some(pieces) => {
                    cut = true;
                    (pieces.into_iter())
                        .map(|piece| piece.into_iter().map(|spot| spot.0).collect())
                        .collect()
                }
            };
            for points in pieces {
                let piece = ExtrusionPath {
                    points,
                    ..path.clone()
                };
                match runs.last_mut() {
                    Some(run) if run.last().is_some_and(|last| goes_on(last, &piece)) => {
                        run.push(piece);
                    }
                    _ => runs.push(vec![piece]),
                }
            }
        }
        if !cut {
            left.extend(line.iter().cloned());
            continue;
        }
        for run in runs {
            let whole: f64 = run.iter().map(|path| length(&path.points)).sum();
            if whole > run[0].flow.scaled_width() as f64 {
                left.extend(run);
            }
        }
    }
    Ok(left)
}

#[cfg(test)]
mod tests {
    use edge_extrusion::{Flow, Role};
    use edge_geom::{Polygon, scaled};

    use super::*;

    fn block(x0: f64, y0: f64, x1: f64, y1: f64) -> ExPolygon {
        ExPolygon {
            contour: Polygon {
                points: [(x0, y0), (x1, y0), (x1, y1), (x0, y1)]
                    .map(|(x, y)| Point2::from_mm(x, y))
                    .to_vec(),
            },
            holes: Vec::new(),
        }
    }

    /// A 10 mm square from its corner at 0, 0, counter-clockwise.
    fn square(at: f64) -> ExtrusionLoop {
        ExtrusionLoop {
            starts: None,
            polygon: block(at, 0.0, at + 10.0, 10.0).contour,
            role: Role::ExternalPerimeter,
            is_hole: false,
            depth: 0,
            flow: Flow::new(0.4, 0.2, 0.4).unwrap(),
            widths: Vec::new(),
            clockwise: false,
            circle_compensation: false,
            no_seam_gap: false,
            brick: Default::default(),
        }
    }

    /// Each loop an island of its own.
    fn walled(loops: Vec<ExtrusionLoop>) -> Perimeters {
        Perimeters {
            islands: (0..loops.len()).map(|at| at..at + 1).collect(),
            loops,
            ..Perimeters::default()
        }
    }

    fn points(path: &ExtrusionPath) -> Vec<(f64, f64)> {
        (path.points.iter())
            .map(|p| (edge_geom::unscaled(p.x), edge_geom::unscaled(p.y)))
            .collect()
    }

    #[test]
    fn a_classic_wall_is_taken_off_a_surface_whole_unless_it_grazes_it() {
        let inner = Flow::new(0.4, 0.2, 0.4).unwrap();
        let wall = |at: f64, depth: usize| ExtrusionLoop {
            depth,
            ..square(at)
        };
        // The surface takes 0.5 mm of the second wall's side and half of
        // the third one; the outer wall over it stays whatever lies there.
        let area = [
            block(9.0, 4.0, 11.0, 14.0),
            block(29.0, 4.0, 31.0, 4.5),
            block(45.0, -1.0, 51.0, 11.0),
        ];
        let mut loops = vec![wall(0.0, 0), wall(20.0, 1), wall(40.0, 1), wall(60.0, 1)];
        let cut = drop_loops_over(&mut loops, 0, &area, &inner).unwrap();
        let left: Vec<i64> = (loops.iter())
            .map(|wall| wall.polygon.points[0].x / scaled(1.0))
            .collect();
        assert_eq!(left, [0, 20, 60]);
        // What they cover, a line's spacing wide all round 40 mm: the
        // third one's less its half over the surface.
        let area_of = |areas: &[ExPolygon]| areas.iter().map(ExPolygon::area_mm2).sum::<f64>();
        let band = 40.0 * inner.spacing;
        assert!((area_of(&cut.kept) - band).abs() < 0.01 * band);
        assert!((area_of(&cut.freed) - band / 2.0).abs() < 0.02 * band);
    }

    #[test]
    fn a_wall_of_changing_width_is_cut_unless_it_would_lose_next_to_nothing() {
        let line = |at: f64| {
            let mut line = ExtrusionLine::new(1, false);
            line.is_closed = true;
            let ring = [
                (0.0, 0.0),
                (10.0, 0.0),
                (10.0, 10.0),
                (0.0, 10.0),
                (0.0, 0.0),
            ];
            line.junctions = (ring.into_iter())
                .map(|(x, y)| Junction {
                    p: Point2::from_mm(at + x, y),
                    w: scaled(0.4),
                    perimeter_index: 1,
                })
                .collect();
            line
        };
        // 0.2 mm of the first wall's right side, 4 mm of the second's, and
        // all of the third.
        let area = [
            block(9.0, 4.0, 11.0, 4.2),
            block(29.0, 3.0, 31.0, 7.0),
            block(39.0, -1.0, 51.0, 11.0),
        ];
        let mut walls = vec![vec![line(0.0), line(20.0), line(40.0)]];
        let kept = cut_lines_over(&mut walls, &area, scaled(0.4)).unwrap();
        let [whole, open] = walls[0].as_slice() else {
            panic!("{}", walls[0].len());
        };
        assert!(whole.is_closed && !open.is_closed);
        // One piece round the start, stopping half a width short each end.
        let points: Vec<Point2> = open.junctions.iter().map(|at| at.p).collect();
        assert_eq!(points.first(), Some(&Point2::from_mm(30.0, 7.2)));
        assert_eq!(points.last(), Some(&Point2::from_mm(30.0, 2.8)));
        assert!((length(&points) - 35.6 * scaled(1.0) as f64).abs() < 10.0);
        assert!(open.junctions.iter().all(|at| at.w == scaled(0.4)));
        let covered: f64 = kept.iter().map(ExPolygon::area_mm2).sum();
        assert!((covered - 16.0).abs() < 0.2, "{covered}");
    }

    #[test]
    fn a_loop_is_left_as_the_line_outside_the_area() {
        let mut walls = walled(vec![square(0.0), square(20.0)]);
        // Its first corner is cut away.
        walls
            .remove_over(&[block(-1.0, -1.0, 2.0, 11.0)], WallSequence::InnerOuter)
            .unwrap();
        assert_eq!(walls.gap_fill.len(), 1);
        assert_eq!(
            points(&walls.gap_fill[0]),
            [(2.0, 0.0), (10.0, 0.0), (10.0, 10.0), (2.0, 10.0)]
        );
        assert_eq!(walls.gap_fill[0].role, Role::ExternalPerimeter);
        // The other island's loop is as it was, and the only one left.
        assert_eq!(walls.loops, [square(20.0)]);
        assert_eq!((walls.islands.len(), walls.islands[0].clone()), (1, 0..1));

        // The far side cut away: one line through the first corner.
        let mut walls = walled(vec![square(0.0)]);
        walls
            .remove_over(&[block(8.0, -1.0, 11.0, 11.0)], WallSequence::InnerOuter)
            .unwrap();
        assert_eq!(walls.gap_fill.len(), 1);
        assert_eq!(
            points(&walls.gap_fill[0]),
            [(8.0, 10.0), (0.0, 10.0), (0.0, 0.0), (8.0, 0.0)]
        );
        assert!(walls.loops.is_empty() && walls.islands.is_empty());
    }

    #[test]
    fn what_is_left_of_loops_keeps_the_wall_order() {
        // An outer wall and the two behind it, outermost first.
        let nested = [0usize, 1, 2].map(|depth| {
            let mut wall = square(0.0);
            let inset = scaled(0.4 * depth as f64);
            for point in &mut wall.polygon.points {
                point.x += if point.x == 0 { inset } else { -inset };
                point.y += if point.y == 0 { inset } else { -inset };
            }
            wall.depth = depth;
            if depth > 0 {
                wall.role = Role::Perimeter;
            }
            wall
        });
        for (name, depths) in [
            (None, [2, 1, 0]),
            (Some("inner wall/outer wall"), [2, 1, 0]),
            (Some("outer wall/inner wall"), [0, 1, 2]),
            (Some("inner-outer-inner wall"), [2, 0, 1]),
        ] {
            let mut walls = walled(vec![nested[0].clone()]);
            walls.loops = nested.to_vec();
            walls.islands = std::iter::once(0..3).collect();
            walls.gap_fill = vec![ExtrusionPath {
                points: vec![Point2::from_mm(1.0, 5.0), Point2::from_mm(7.0, 5.0)],
                role: Role::GapFill,
                flow: nested[0].flow,
                in_turn: false,
                part: 0,
            }];
            walls
                .remove_over(&[block(8.0, -1.0, 11.0, 11.0)], WallSequence::named(name))
                .unwrap();
            // The line in the gap between them goes after the walls.
            let last = walls.gap_fill.pop().unwrap();
            assert_eq!(last.role, Role::GapFill);
            let laid: Vec<usize> = (walls.gap_fill.iter())
                .map(|line| (points(line)[1].0 / 0.4).round() as usize)
                .collect();
            assert_eq!(laid, depths, "{name:?}");
        }
    }

    #[test]
    fn a_stub_shorter_than_it_is_wide_goes_too() {
        let mut walls = walled(vec![square(0.0)]);
        // Leaves 0.3 mm of one side, and 3 mm of the one across.
        let area = [block(-1.0, 0.3, 11.0, 7.0), block(-1.0, -1.0, 11.0, 0.05)];
        walls
            .remove_over(
                &[&area[..], &[block(-1.0, 6.0, 9.95, 11.0)]].concat(),
                WallSequence::InnerOuter,
            )
            .unwrap();
        assert_eq!(walls.gap_fill.len(), 1);
        assert_eq!(points(&walls.gap_fill[0])[0], (10.0, 7.0));
    }

    #[test]
    fn a_line_of_changing_width_is_judged_whole() {
        // Three pieces 0.3 mm long and 0.4 to 0.5 wide, one line: 0.9 mm.
        let piece = |x: f64, width: f64| ExtrusionPath {
            points: vec![Point2::from_mm(x, 0.0), Point2::from_mm(x + 0.3, 0.0)],
            role: Role::GapFill,
            flow: Flow::new(width, 0.2, 0.4).unwrap(),
            in_turn: false,
            part: 0,
        };
        let line = vec![piece(0.0, 0.4), piece(0.3, 0.45), piece(0.6, 0.5)];
        let left = |x: f64| {
            let area = [block(x, -1.0, 2.0, 1.0)];
            let left = lines_left(&line, &area).unwrap();
            left.iter().map(ExtrusionPath::length_mm).sum::<f64>()
        };
        assert!((left(0.7) - 0.7).abs() < 1e-6);
        assert_eq!(left(0.35), 0.0);
        assert!((left(1.0) - 0.9).abs() < 1e-6);
    }

    #[test]
    fn a_cut_loop_keeps_the_width_it_had_there() {
        let wide = ExtrusionLoop {
            widths: [0.4, 0.4, 0.6, 0.6].map(scaled).to_vec(),
            ..square(0.0)
        };
        let runs = runs_of_loop(&wide, &[block(-1.0, 5.0, 11.0, 11.0)]);
        // Halfway up the side that widens from 0.4 to 0.6 mm.
        let runs = runs.unwrap().unwrap();
        assert_eq!(runs.len(), 1);
        let ends = [runs[0][0], runs[0][runs[0].len() - 1]];
        for (point, width) in ends {
            assert_eq!(edge_geom::unscaled(point.y), 5.0);
            assert!((width - 500_000.0).abs() < 1.0, "{width}");
        }
    }
}
