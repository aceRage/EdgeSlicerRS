//! Sparse patterns with several lines beside one another where they
//! otherwise have one (`fill_multiline`): the pattern lies as many times
//! further apart, so that the fill is as dense as before with fewer and
//! thicker walls.

use std::collections::HashMap;

use edge_clip::ClipError;
use edge_geom::{Coord, Point2, UNITS_PER_MM};

use crate::Pattern;

/// Whether a pattern can be laid so. The others lay one line whatever is
/// asked: the reference's process page takes the setting back to 1 for
/// them (ConfigManipulation.cpp), and for triangles and quarter cubic as
/// well, though its slicer lays those.
pub(crate) fn takes_several(pattern: Pattern) -> bool {
    !matches!(
        pattern,
        Pattern::ZigZag
            | Pattern::CrossZag
            | Pattern::LockedZag
            | Pattern::Hilbert
            | Pattern::Archimedean
            | Pattern::Octagram
            | Pattern::Concentric
            | Pattern::Line
    )
}

/// How far each of `count` lines lies to the side of the one it stands
/// for, in lines.
pub(crate) fn offsets(count: usize) -> impl Iterator<Item = f64> {
    (0..count).map(move |line| line as f64 - (count - 1) as f64 / 2.0)
}

/// Each line `count` times, `spacing` mm apart: every point moved square to
/// the way from the point before it to the one after (FillBase.cpp
/// `multiline_fill`).
pub(crate) fn copies(lines: Vec<Vec<Point2>>, count: usize, spacing: f64) -> Vec<Vec<Point2>> {
    if count <= 1 {
        return lines;
    }
    // A point there twice, as where a row of honeycomb cells meets the next,
    // would be moved two ways and kink the line.
    let mut lines = lines;
    for line in &mut lines {
        line.dedup();
    }
    let mut all = Vec::with_capacity(lines.len() * count);
    for by in offsets(count) {
        let by = (by * spacing * UNITS_PER_MM) as f32;
        for line in &lines {
            let n = line.len();
            if n < 2 {
                continue;
            }
            let closed = line[0] == line[n - 1];
            all.push(
                (0..n)
                    .map(|at| {
                        let (from, to) = match at {
                            _ if closed && (at == 0 || at == n - 1) => (line[n - 2], line[1]),
                            0 => (line[0], line[1]),
                            _ if at == n - 1 => (line[n - 2], line[n - 1]),
                            _ => (line[at - 1], line[at + 1]),
                        };
                        let (x, y) = ((to.x - from.x) as f32, (to.y - from.y) as f32);
                        let length = (x * x + y * y).sqrt();
                        if length == 0.0 {
                            return line[at];
                        }
                        Point2 {
                            x: line[at].x + (-y / length * by) as Coord,
                            y: line[at].y + (x / length * by) as Coord,
                        }
                    })
                    .collect(),
            );
        }
    }
    all
}

/// Each straight line `count` times in turn, `spacing` units apart
/// (FillAdaptive.cpp `crossing_copies`). Unlike [`copies`] moved by the
/// nearest whole units: two of them at 60 degrees to an outline meet it so
/// far apart that they are only just joined there.
pub(crate) fn walls(lines: &[Vec<Point2>], count: usize, spacing: f64) -> Vec<Vec<Point2>> {
    let mut all = Vec::with_capacity(lines.len() * count);
    for line in lines {
        let [a, .., b] = line[..] else { continue };
        let (x, y) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
        let long = x.hypot(y);
        for number in 0..count {
            let by = (number as f64 - 0.5 * (count as f64 - 1.0)) * spacing;
            let moved = |p: Point2| Point2 {
                x: p.x + (-y / long * by).round() as Coord,
                y: p.y + (x / long * by).round() as Coord,
            };
            all.push(vec![moved(a), moved(b)]);
        }
    }
    all
}

/// Each line `count` times, `spacing` units apart: itself for an odd
/// count, and closed outlines about it (FillBase.cpp
/// `multiline_outlines`). Lines that turn back where they would cross
/// keep apart this way.
pub(crate) fn outlines(
    lines: Vec<Vec<Point2>>,
    count: usize,
    spacing: f64,
) -> Result<Vec<Vec<Point2>>, ClipError> {
    if count <= 1 {
        return Ok(lines);
    }
    let mut all = Vec::new();
    for by in offsets(count).filter(|by| *by > 0.0) {
        let by = f64::from((by * spacing) as f32);
        let ground = edge_clip::thicken_mitred(lines.iter().map(Vec::as_slice), by, 0.002 * by)?;
        for ring in ground.iter().flat_map(edge_geom::ExPolygon::rings) {
            let mut ring = ring.points.clone();
            ring.extend(ring.first().copied());
            all.push(ring);
        }
    }
    if count % 2 == 1 {
        let mut lines = lines;
        lines.append(&mut all);
        all = lines;
    }
    Ok(all)
}

/// Where the closed ones of these lines start.
pub(crate) fn starts(lines: &[Vec<Point2>]) -> Vec<Point2> {
    (lines.iter())
        .filter(|line| line.first() == line.last())
        .filter_map(|line| line.first().copied())
        .collect()
}

/// Puts back together the two pieces of a closed outline that clipping has
/// cut where it starts (FillBase.cpp `join_cut_outlines`).
pub(crate) fn rejoined(pieces: Vec<Vec<Point2>>, starts: &[Point2]) -> Vec<Vec<Point2>> {
    let mut begins: HashMap<Point2, usize> = HashMap::new();
    for (index, piece) in pieces.iter().enumerate() {
        if let [first, .., last] = piece[..]
            && first != last
            && starts.contains(&first)
        {
            begins.insert(first, index);
        }
    }
    let mut pieces: Vec<Option<Vec<Point2>>> = pieces.into_iter().map(Some).collect();
    for index in 0..pieces.len() {
        let Some(end) = pieces[index].as_ref().and_then(|piece| piece.last()) else {
            continue;
        };
        if let Some(&next) = begins.get(end)
            && next != index
            && let Some(rest) = pieces[next].take()
            && let Some(piece) = pieces[index].as_mut()
        {
            piece.extend_from_slice(&rest[1..]);
        }
    }
    pieces.into_iter().flatten().collect()
}

/// Leaves out what lies on a line already there, less than three quarters
/// of a line's width off, where the walls of two sets of lines run into
/// one another (FillRectilinear.cpp `remove_overlapped`): told by the
/// lines' middles, for they are all parallel.
pub(crate) fn apart(lines: Vec<Vec<Point2>>, width: Coord) -> Vec<Vec<Point2>> {
    let least = (0.75 * width as f64) as Coord;
    if least <= 0 {
        return lines;
    }
    let mut taken: HashMap<(Coord, Coord), Vec<Point2>> = HashMap::new();
    let mut kept = Vec::with_capacity(lines.len());
    for line in lines {
        let (Some(a), Some(b)) = (line.first(), line.last()) else {
            continue;
        };
        let middle = Point2 {
            x: (a.x + b.x) / 2,
            y: (a.y + b.y) / 2,
        };
        let cell = (middle.x.div_euclid(least), middle.y.div_euclid(least));
        let near = |other: &Point2| {
            let (x, y) = (other.x - middle.x, other.y - middle.y);
            x * x + y * y < least * least
        };
        let covered = (-1..=1).any(|dx| {
            (-1..=1).any(|dy| {
                (taken.get(&(cell.0 + dx, cell.1 + dy))).is_some_and(|there| there.iter().any(near))
            })
        });
        if !covered {
            taken.entry(cell).or_default().push(middle);
            kept.push(line);
        }
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(points: &[(f64, f64)]) -> Vec<Point2> {
        points.iter().map(|&(x, y)| Point2::from_mm(x, y)).collect()
    }

    #[test]
    fn lines_lie_evenly_about_the_one_they_stand_for() {
        assert_eq!(offsets(1).collect::<Vec<_>>(), [0.0]);
        assert_eq!(offsets(2).collect::<Vec<_>>(), [-0.5, 0.5]);
        assert_eq!(offsets(3).collect::<Vec<_>>(), [-1.0, 0.0, 1.0]);
    }

    #[test]
    fn a_line_is_copied_to_either_side() {
        // All of the first copies before any of the second.
        let lines = vec![
            line(&[(0.0, 0.0), (10.0, 0.0)]),
            line(&[(0.0, 5.0), (0.0, 9.0)]),
        ];
        let laid = copies(lines.clone(), 2, 0.4);
        assert_eq!(
            laid,
            [
                line(&[(0.0, -0.2), (10.0, -0.2)]),
                line(&[(0.2, 5.0), (0.2, 9.0)]),
                line(&[(0.0, 0.2), (10.0, 0.2)]),
                line(&[(-0.2, 5.0), (-0.2, 9.0)]),
            ]
        );
        assert_eq!(copies(lines.clone(), 1, 0.4), lines);
    }

    #[test]
    fn a_corner_moves_square_to_the_chord_past_it() {
        // Up to (1, 1) and down again: the chord over the corner lies
        // along x, so the corner goes straight up.
        let laid = copies(vec![line(&[(0.0, 0.0), (1.0, 1.0), (2.0, 0.0)])], 3, 0.5);
        assert_eq!(laid[1], line(&[(0.0, 0.0), (1.0, 1.0), (2.0, 0.0)]));
        assert_eq!(laid[2][1], Point2::from_mm(1.0, 1.5));
        assert_eq!(laid[0][1], Point2::from_mm(1.0, 0.5));
        // A ring's join moves as its other corners do, and stays closed.
        let ring = line(&[(0.0, 0.0), (4.0, 0.0), (4.0, 4.0), (0.0, 4.0), (0.0, 0.0)]);
        let laid = copies(vec![ring], 2, 2f64.sqrt() * 2.0);
        assert_eq!(laid[1][0], laid[1][4]);
        assert!((laid[1][0].x - 1_000_000).abs() <= 1 && (laid[1][0].y - 1_000_000).abs() <= 1);
    }

    /// Two walls at 60 degrees to an outline meet it twice their spacing
    /// apart, which is just what joins them there: a unit too near and
    /// they are not.
    #[test]
    fn walls_lie_the_nearest_whole_unit_to_their_spacing() {
        let spacing = 407_079.6;
        let line = |x: i64, y: i64| vec![Point2 { x: 0, y: 0 }, Point2 { x, y }];
        let level = walls(&[line(9_000_000, 0)], 2, spacing);
        assert_eq!(level[0][0].y, -203_540);
        assert_eq!(level[1][0].y, 203_540);
        let odd = walls(&[line(0, 9_000_000)], 3, spacing);
        let xs: Vec<i64> = odd.iter().map(|wall| wall[0].x).collect();
        assert_eq!(xs, [407_080, 0, -407_080]);
        // And so do the sides of an outline about a line.
        let round = outlines(vec![line(9_000_000, 0)], 2, spacing).unwrap();
        let far = round[0].iter().map(|p| p.y).max();
        assert_eq!(far, Some(203_540));
    }

    #[test]
    fn outlines_go_round_a_line_and_keep_it_for_an_odd_count() {
        let straight = vec![line(&[(0.0, 0.0), (10.0, 0.0)])];
        let two = outlines(straight.clone(), 2, 400_000.0).unwrap();
        assert_eq!(two.len(), 1);
        assert_eq!(two[0].first(), two[0].last());
        let (low, high) = (two[0].iter()).fold((0, 0), |(low, high): (Coord, Coord), p| {
            (low.min(p.y), high.max(p.y))
        });
        assert_eq!((low, high), (-200_000, 200_000));
        let three = outlines(straight.clone(), 3, 400_000.0).unwrap();
        assert_eq!((three.len(), &three[0]), (2, &straight[0]));
    }

    #[test]
    fn an_outline_cut_where_it_starts_is_put_together() {
        let start = Point2::from_mm(0.0, 0.0);
        let pieces = vec![
            line(&[(0.0, 0.0), (5.0, 0.0)]),
            line(&[(5.0, 1.0), (0.0, 1.0), (0.0, 0.0)]),
        ];
        assert_eq!(
            rejoined(pieces.clone(), &[start]),
            [line(&[(5.0, 1.0), (0.0, 1.0), (0.0, 0.0), (5.0, 0.0)])]
        );
        // Not where two lines only happen to meet.
        assert_eq!(rejoined(pieces.clone(), &[]), pieces);
    }

    #[test]
    fn a_line_on_one_already_there_is_left_out() {
        let lines = vec![
            line(&[(0.0, 0.0), (10.0, 0.0)]),
            line(&[(0.0, 0.29), (10.0, 0.29)]),
            line(&[(0.0, 0.31), (10.0, 0.31)]),
        ];
        // Three quarters of 0.4 mm is 0.3 mm.
        let kept = apart(lines.clone(), 400_000);
        assert_eq!(kept, [lines[0].clone(), lines[2].clone()]);
    }
}
