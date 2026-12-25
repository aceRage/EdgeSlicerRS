//! Parts that say where the seams near them go (GCode/PreciseSeam.cpp).
//!
//! Such a part is not printed. Where it cuts an outer wall it either pins
//! the wall's seam to one place, the middle of the stretch inside it or
//! one of its ends, or says of all of the stretch that seams are wanted
//! there, kept off, or neither, over what is painted. The wall is given
//! points where the stretch ends, so that the place can be hit exactly.
//!
//! As there, one seam is all a wall gets of a pinning part, at the first
//! place the part cuts it; and where a part goes right through a body, so
//! that one piece of it touches the wall in several stretches, only one of
//! them counts ([`Troubles`] says so): the one with the most corners, as
//! the reference counts it, and of several with as many the longest, where
//! the reference takes the one its clipping library lists first.

use edge_geom::{Coord, ExPolygon, Point2, Polygon};
use edge_mesh::Mesh;

use crate::{GcodeError, seam};

/// What a part asks of the seams in it (Model.hpp `ModelVolumeType`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreciseSeam {
    /// The seam goes to the middle of the stretch.
    Center,
    /// To where the stretch begins, going round counter-clockwise.
    Left,
    /// To where it ends.
    Right,
    /// Seams are wanted in it.
    Enforced,
    /// Seams are kept out of it.
    Blocked,
    /// Neither, over a part or paint below it that says one of them.
    Neutral,
}

impl PreciseSeam {
    fn pins(self) -> bool {
        matches!(self, Self::Center | Self::Left | Self::Right)
    }
}

/// A part that places seams, where it stands on the bed, in mm.
#[derive(Clone, Copy, Debug)]
pub struct SeamHelper<'a> {
    pub kind: PreciseSeam,
    pub mesh: &'a Mesh,
}

/// What stood in the way of following such parts to the letter
/// (`PreciseSeamWarnings`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Troubles {
    /// A pinning part cuts a wall in more places than one.
    pub several: bool,
    /// A part goes right through what is printed.
    pub through: bool,
    /// A part's cut has a hole in it: it is passed over there.
    pub hollow: bool,
    /// A part holds a whole wall: it is passed over there.
    pub around: bool,
}

impl Troubles {
    pub fn any(self) -> bool {
        self != Self::default()
    }

    pub(crate) fn or(self, other: Self) -> Self {
        Self {
            several: self.several || other.several,
            through: self.through || other.through,
            hollow: self.hollow || other.hollow,
            around: self.around || other.around,
        }
    }
}

/// How far off the wall a point of the cut may lie and be on it, squared,
/// in nm² (`MACHINE_PRECISION_SQUARED`); the middle of an edge, halved to
/// whole nanometres, half a nm² further (`EDGE_CENTER_THRESHOLD`).
const ON_WALL: f64 = 2.5;
const MIDDLE_ON_WALL: f64 = ON_WALL + 0.5;
/// Points closer than this are one, and as far from a stretch's ends the
/// wall is given a point beyond it, in nm (`TOLERANCE_LINEAR`).
const APART: f64 = 1000.0;
/// How far apart places are looked at along a stretch seams are wanted in,
/// in nm (`SeamPlacer::enforcer_oversampling_distance`).
const STEP: f64 = 200_000.0;

/// What such parts are at one height, in their object's frame, those that
/// pin a seam first and in their order; the others last to first, so that
/// the first of them has the last word (`init_precise_seam_data`).
#[derive(Clone, Debug, Default)]
pub(crate) struct Cuts {
    pinning: Vec<(PreciseSeam, Vec<Vec<ExPolygon>>)>,
    hinting: Vec<(PreciseSeam, Vec<Vec<ExPolygon>>)>,
    troubles: Troubles,
}

impl Cuts {
    /// Cuts the parts at the height `z` of an object whose middle is at
    /// `centre` on the bed, and whose own height 0 is at `floor` in the
    /// parts' coordinates.
    pub(crate) fn at(
        helpers: &[SeamHelper<'_>],
        centre: Point2,
        floor: f64,
        z: f64,
    ) -> Result<Self, GcodeError> {
        let mut cuts = Self::default();
        for helper in helpers {
            let body = edge_slice::Body {
                solid: helper.mesh,
                negative: None,
                filament: 0,
                cut: None,
            };
            let mut regions: Vec<ExPolygon> = edge_slice::slice_regions(&[body], &[z + floor], 0)
                .map_err(crate::helper_error)?
                .into_iter()
                .flat_map(|layer| layer.regions)
                .collect();
            if regions.is_empty() {
                continue;
            }
            // "has holes": the whole part is passed over at this height.
            if regions.iter().any(|region| !region.holes.is_empty()) {
                cuts.troubles.hollow = true;
                continue;
            }
            for point in regions.iter_mut().flat_map(|r| &mut r.contour.points) {
                point.x -= centre.x;
                point.y -= centre.y;
            }
            let found = (
                helper.kind,
                regions.into_iter().map(|region| vec![region]).collect(),
            );
            if helper.kind.pins() {
                cuts.pinning.push(found);
            } else {
                cuts.hinting.push(found);
            }
        }
        cuts.hinting.reverse();
        Ok(cuts)
    }

    pub(crate) fn troubles(&self) -> Troubles {
        self.troubles
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.pinning.is_empty() && self.hinting.is_empty()
    }
}

/// A stretch of a wall in a part that hints: from its first point round
/// counter-clockwise to its last.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Hint {
    pub(crate) kind: PreciseSeam,
    pub(crate) from: Point2,
    pub(crate) to: Point2,
}

/// What the parts make of a wall.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Settled {
    /// Where its seam is to be: one of its points.
    pub(crate) pinned: Option<Point2>,
    /// In the order they are to be taken in, each over those before it.
    pub(crate) hints: Vec<Hint>,
    pub(crate) troubles: Troubles,
}

/// Gives a wall, whose points go round counter-clockwise, the points the
/// parts need on it, and says where they want its seam.
pub(crate) fn settle(wall: &mut Vec<Point2>, cuts: &Cuts) -> Result<Settled, GcodeError> {
    let mut settled = Settled::default();
    // Points twice over would keep the wall from being given more beside
    // them (`extract_perimeter_polygons`).
    wall.dedup();
    while wall.len() > 1 && wall.first() == wall.last() {
        wall.pop();
    }
    if wall.len() < 3 || cuts.is_empty() {
        return Ok(settled);
    }
    settled.pinned = pin(wall, cuts, &mut settled.troubles)?;
    if settled.pinned.is_none() {
        settled.hints = hint(wall, cuts, &mut settled.troubles)?;
    }
    Ok(settled)
}

/// A stretch of a wall inside a part: its points, going round
/// counter-clockwise, each with the corner of the wall its edge leaves.
struct Stretch {
    points: Vec<Point2>,
    edges: Vec<usize>,
}

/// The pieces of a wall's inside that are in one piece of a part, or none
/// where they do not meet.
fn pieces(
    wall: &[Point2],
    part: &[ExPolygon],
    troubles: &mut Troubles,
) -> Result<Vec<Polygon>, GcodeError> {
    if !meet(wall, &part[0].contour.points) {
        return Ok(Vec::new());
    }
    let inside = [ExPolygon {
        contour: Polygon {
            points: wall.to_vec(),
        },
        holes: Vec::new(),
    }];
    let found = edge_clip::intersection(&inside, part).map_err(crate::helper_error)?;
    if !troubles.through {
        // More than one piece left outside: it goes right through. One
        // with a hole is wrapped round the wall.
        let left = edge_clip::difference(part, &inside).map_err(crate::helper_error)?;
        troubles.through = left.len() > 1 && left.iter().all(|piece| piece.holes.is_empty());
    }
    Ok((found.into_iter())
        .flat_map(|piece| std::iter::once(piece.contour).chain(piece.holes))
        .map(|mut ring| {
            if ring.signed_area_mm2() < 0.0 {
                ring.points.reverse();
            }
            ring
        })
        .collect())
}

/// Whether the boxes round two outlines meet.
fn meet(a: &[Point2], b: &[Point2]) -> bool {
    let reach = |points: &[Point2], of: fn(&Point2) -> Coord| {
        let values = || points.iter().map(of);
        (values().min().unwrap_or(0), values().max().unwrap_or(0))
    };
    [(|p: &Point2| p.x) as fn(&Point2) -> Coord, |p| p.y]
        .into_iter()
        .all(|of| {
            let (a, b) = (reach(a, of), reach(b, of));
            a.0 <= b.1 && b.0 <= a.1
        })
}

fn length(a: Point2, b: Point2) -> f64 {
    ((b.x - a.x) as f64).hypot((b.y - a.y) as f64)
}

/// The stretch of a wall one piece of it inside a part has in common with
/// it (`common_segment_in_intersection`): of several the one with the most
/// points, then the longest.
fn common(piece: &Polygon, wall: &[Point2], troubles: &mut Troubles) -> Option<Stretch> {
    let points = &piece.points;
    let count = points.len();
    if count < 2 {
        return None;
    }
    let near = |point: Point2, reach: f64| {
        // A corner of the wall is on the edge that leaves it.
        if let Some(at) = wall.iter().position(|corner| *corner == point) {
            return Some(at);
        }
        let (edge, on) = seam::project(wall, point);
        (length(point, on).powi(2) <= reach).then_some(edge)
    };
    let on: Vec<Option<usize>> = (points.iter()).map(|point| near(*point, ON_WALL)).collect();
    // Whether the edge that leaves each point runs along the wall: its
    // ends are on it and its middle is. The reference asks for the middle
    // only where all of the points are on the wall, and so takes a cut
    // right across a body for a part of its wall where they are not.
    let along: Vec<bool> = (0..count)
        .map(|at| {
            let next = (at + 1) % count;
            let (a, b) = (points[at], points[next]);
            let middle = Point2 {
                x: (a.x + b.x) / 2,
                y: (a.y + b.y) / 2,
            };
            on[at].is_some() && on[next].is_some() && near(middle, MIDDLE_ON_WALL).is_some()
        })
        .collect();
    if along.iter().all(|along| *along) {
        troubles.around = true;
        return None;
    }
    let mut best: Option<(usize, f64, usize)> = None;
    for start in 0..count {
        if along[(start + count - 1) % count] || !along[start] {
            continue;
        }
        let edges = (0..count)
            .take_while(|step| along[(start + step) % count])
            .count();
        let long: f64 = (0..edges)
            .map(|step| {
                length(
                    points[(start + step) % count],
                    points[(start + step + 1) % count],
                )
            })
            .sum();
        // Of two the same, the one that starts at the lesser point,
        // wherever the piece is listed from.
        let first = |start: usize| (points[start].x, points[start].y);
        if best.is_none_or(|(most, longest, from)| {
            (edges, long) > (most, longest)
                || (edges, long) == (most, longest) && first(start) < first(from)
        }) {
            best = Some((edges, long, start));
        }
    }
    let (edges, _, start) = best?;
    let taken: Vec<usize> = (0..=edges).map(|step| (start + step) % count).collect();
    Some(Stretch {
        points: taken.iter().map(|at| points[*at]).collect(),
        edges: taken.iter().filter_map(|at| on[*at]).collect(),
    })
}

/// The middle of a stretch by its length, on the wall
/// (`segment_center`).
fn middle(stretch: &Stretch, wall: &[Point2]) -> (Point2, usize) {
    let half = (stretch.points.windows(2))
        .map(|pair| length(pair[0], pair[1]))
        .sum::<f64>()
        / 2.0;
    let mut gone = 0.0;
    let mut place = stretch.points[0];
    for pair in stretch.points.windows(2) {
        let edge = length(pair[0], pair[1]);
        if edge > 0.0 && gone + edge > half {
            let along = (half - gone) / edge;
            place = Point2 {
                x: pair[0].x + (along * (pair[1].x - pair[0].x) as f64) as Coord,
                y: pair[0].y + (along * (pair[1].y - pair[0].y) as f64) as Coord,
            };
            break;
        }
        gone += edge;
    }
    let (edge, on) = seam::project(wall, place);
    (on, edge)
}

/// Puts a point on the edge of a wall that leaves corner `edge`, or takes
/// the end of the edge it is as good as at; answers the point and its
/// place (`insert_point_into_perimeter`). On the last edge it goes last,
/// so that the places of the corners before it hold.
fn insert(wall: &mut Vec<Point2>, point: Point2, edge: usize) -> (Point2, usize) {
    let next = (edge + 1) % wall.len();
    for corner in [edge, next] {
        if length(point, wall[corner]) < APART {
            return (wall[corner], corner);
        }
    }
    wall.insert(edge + 1, point);
    (point, edge + 1)
}

/// Gives a wall a point a micrometre after its corner `at`, or before it,
/// where the edge there is long enough (`refine_at_vertex`).
fn refine(wall: &mut Vec<Point2>, at: usize, after: bool) {
    let count = wall.len();
    let edge = if after { at } else { (at + count - 1) % count };
    let (a, b) = (wall[edge], wall[(edge + 1) % count]);
    let long = length(a, b);
    if long < 2.0 * APART {
        return;
    }
    let by = |d: Coord| (APART * (d as f64 / long)) as Coord;
    let (dx, dy) = (by(b.x - a.x), by(b.y - a.y));
    let point = if after {
        Point2 {
            x: a.x + dx,
            y: a.y + dy,
        }
    } else {
        Point2 {
            x: b.x - dx,
            y: b.y - dy,
        }
    };
    wall.insert(edge + 1, point);
}

/// The place the first pinning part that cuts the wall pins its seam to
/// (`insert_strong_seam_point`).
fn pin(
    wall: &mut Vec<Point2>,
    cuts: &Cuts,
    troubles: &mut Troubles,
) -> Result<Option<Point2>, GcodeError> {
    for (kind, parts) in &cuts.pinning {
        for (index, part) in parts.iter().enumerate() {
            let found = pieces(wall, part, troubles)?;
            troubles.several |= found.len() > 1;
            for piece in &found {
                let Some(stretch) = common(piece, wall, troubles) else {
                    continue;
                };
                let last = stretch.points.len() - 1;
                let (point, edge) = match kind {
                    PreciseSeam::Left => (stretch.points[0], stretch.edges[0]),
                    PreciseSeam::Right => (stretch.points[last], stretch.edges[last]),
                    _ => middle(&stretch, wall),
                };
                let (point, at) = insert(wall, point, edge);
                // After it first: a point before it moves it along.
                refine(wall, at, true);
                refine(wall, at, false);
                for other in &parts[index + 1..] {
                    if troubles.several {
                        break;
                    }
                    troubles.several = !pieces(wall, other, &mut Troubles::default())?.is_empty();
                }
                return Ok(Some(point));
            }
        }
    }
    Ok(None)
}

/// The stretches of the wall in parts that hint
/// (`collect_weak_modifier_segments`).
fn hint(
    wall: &mut Vec<Point2>,
    cuts: &Cuts,
    troubles: &mut Troubles,
) -> Result<Vec<Hint>, GcodeError> {
    let mut hints = Vec::new();
    // Each end: how far round the wall it is, whose, and on which edge.
    let mut ends: Vec<(f64, usize, bool, usize)> = Vec::new();
    let mut round = Vec::with_capacity(wall.len());
    let mut gone = 0.0;
    for at in 0..wall.len() {
        round.push(gone);
        gone += length(wall[at], wall[(at + 1) % wall.len()]);
    }
    for (kind, parts) in &cuts.hinting {
        for part in parts {
            for piece in &pieces(wall, part, troubles)? {
                let Some(stretch) = common(piece, wall, troubles) else {
                    continue;
                };
                let last = stretch.points.len() - 1;
                for (first, at) in [(true, 0), (false, last)] {
                    let edge = stretch.edges[at];
                    let place = round[edge] + length(wall[edge], stretch.points[at]);
                    ends.push((place, hints.len(), first, edge));
                }
                hints.push(Hint {
                    kind: *kind,
                    from: stretch.points[0],
                    to: stretch.points[last],
                });
            }
        }
    }
    if hints.is_empty() {
        return Ok(hints);
    }
    // The furthest round first: the corners before it keep their places.
    ends.sort_by(|a, b| b.0.total_cmp(&a.0));
    for (_, whose, first, edge) in ends {
        let hint = &mut hints[whose];
        let end = if first { &mut hint.from } else { &mut hint.to };
        *end = insert(wall, *end, edge).0;
    }
    // A point just outside every stretch, from the last corner back.
    for at in (0..wall.len()).rev() {
        let corner = wall[at];
        if hints.iter().any(|hint| hint.to == corner) {
            refine(wall, at, true);
        }
        if hints.iter().any(|hint| hint.from == corner) {
            refine(wall, at, false);
        }
    }
    // Places enough along what seams are wanted in.
    let mut wanted = vec![false; wall.len()];
    for hint in &hints {
        for at in within(wall.len(), hint, |at, end| wall[at] == end) {
            wanted[at] = hint.kind == PreciseSeam::Enforced;
        }
    }
    let mut finer = Vec::with_capacity(wall.len());
    for (at, &corner) in wall.iter().enumerate() {
        finer.push(corner);
        let next = wall[(at + 1) % wall.len()];
        let long = length(corner, next);
        if !wanted[at] || long <= STEP {
            continue;
        }
        let steps = (long / STEP).ceil();
        for step in 1..steps as usize {
            let along = step as f64 / steps;
            finer.push(Point2 {
                x: corner.x + (along * (next.x - corner.x) as f64) as Coord,
                y: corner.y + (along * (next.y - corner.y) as f64) as Coord,
            });
        }
    }
    *wall = finer;
    Ok(hints)
}

/// The places of the points of a stretch, from its first to its last and
/// on past the end of the wall, among `count`; `is` says whether a place is
/// at a point. None where an end is not found.
pub(crate) fn within(count: usize, hint: &Hint, is: impl Fn(usize, Point2) -> bool) -> Vec<usize> {
    let find = |point: Point2| (0..count).find(|at| is(*at, point));
    let Some((from, to)) = find(hint.from).zip(find(hint.to)) else {
        return Vec::new();
    };
    (0..=(to + count - from) % count)
        .map(|step| (from + step) % count)
        .collect()
}

#[cfg(test)]
mod tests {
    use edge_mesh::primitives::cuboid;

    use super::*;

    fn block(from: [f32; 2], to: [f32; 2]) -> Mesh {
        Mesh::from_triangle_soup(cuboid([from[0], from[1], 0.0], [to[0], to[1], 5.0]))
    }

    /// A 20 mm square wall round the middle of its object, with parts by
    /// their kinds and their least and greatest corners.
    fn on_a_square(parts: &[(PreciseSeam, Mesh)]) -> (Vec<Point2>, Settled) {
        let helpers: Vec<SeamHelper<'_>> = (parts.iter())
            .map(|(kind, mesh)| SeamHelper { kind: *kind, mesh })
            .collect();
        let centre = Point2::from_mm(100.0, 50.0);
        let cuts = Cuts::at(&helpers, centre, 0.0, 1.0).unwrap();
        let mut wall: Vec<Point2> = [(-10.0, -10.0), (10.0, -10.0), (10.0, 10.0), (-10.0, 10.0)]
            .map(|(x, y)| Point2::from_mm(x, y))
            .to_vec();
        let mut settled = settle(&mut wall, &cuts).unwrap();
        settled.troubles = settled.troubles.or(cuts.troubles());
        (wall, settled)
    }

    /// A box over the front of the wall from 2 to 7 mm right of its
    /// middle, and one over its front left corner.
    fn front() -> Mesh {
        block([102.0, 35.0], [107.0, 45.0])
    }
    fn corner() -> Mesh {
        block([85.0, 35.0], [94.0, 42.0])
    }

    #[test]
    fn a_part_pins_the_seam_to_the_middle_or_an_end_of_what_it_holds() {
        use PreciseSeam::{Center, Left, Right};
        for (kind, x) in [(Center, 4.5), (Left, 2.0), (Right, 7.0)] {
            let (wall, settled) = on_a_square(&[(kind, front())]);
            let at = Point2::from_mm(x, -10.0);
            assert_eq!(settled.pinned, Some(at), "{kind:?}");
            assert_eq!(settled.troubles, Troubles::default());
            // The wall has that point, and one a micrometre to each side.
            let place = wall.iter().position(|point| *point == at).unwrap();
            assert_eq!(wall.len(), 7);
            assert_eq!(
                wall[place - 1],
                Point2 {
                    x: at.x - 1000,
                    ..at
                }
            );
            assert_eq!(
                wall[place + 1],
                Point2 {
                    x: at.x + 1000,
                    ..at
                }
            );
        }
        // Round a corner the middle goes by the length: 2 mm down the side
        // and then 5 along the front.
        let (wall, settled) = on_a_square(&[(Center, block([80.0, 30.0], [95.0, 42.0]))]);
        assert_eq!(settled.pinned, Some(Point2::from_mm(-8.5, -10.0)));
        assert_eq!(wall.len(), 7);
        // The first that cuts the wall is the one that counts.
        let far = block([200.0, 0.0], [210.0, 10.0]);
        let (_, settled) = on_a_square(&[(Left, far), (Right, front()), (Left, corner())]);
        assert_eq!(settled.pinned, Some(Point2::from_mm(7.0, -10.0)));
    }

    #[test]
    fn a_part_hints_over_a_stretch_the_first_having_the_last_word() {
        use PreciseSeam::{Blocked, Enforced};
        let (wall, settled) = on_a_square(&[(Blocked, front()), (Enforced, corner())]);
        assert_eq!(settled.pinned, None);
        let kinds: Vec<PreciseSeam> = settled.hints.iter().map(|hint| hint.kind).collect();
        assert_eq!(kinds, [Enforced, Blocked]);
        let mm = |x, y| Point2::from_mm(x, y);
        let ends: Vec<_> = (settled.hints.iter())
            .map(|hint| (hint.from, hint.to))
            .collect();
        assert_eq!(
            ends,
            [
                (mm(-10.0, -8.0), mm(-6.0, -10.0)),
                (mm(2.0, -10.0), mm(7.0, -10.0)),
            ]
        );
        // The stretch round the corner has a place every fifth of a mm, 2 mm
        // and 4 of them, and goes on past the wall's last point.
        let held = |hint: &Hint| within(wall.len(), hint, |at, end| wall[at] == end);
        assert_eq!(held(&settled.hints[0]).len(), 10 + 20 + 1);
        assert_eq!(held(&settled.hints[1]).len(), 2);
        // One that pins leaves nothing for the others to say.
        let (_, settled) = on_a_square(&[(Enforced, corner()), (PreciseSeam::Left, front())]);
        assert!(settled.pinned.is_some() && settled.hints.is_empty());
    }

    #[test]
    fn what_cannot_be_followed_to_the_letter_is_told() {
        use PreciseSeam::{Center, Enforced};
        let told = |parts: &[(PreciseSeam, Mesh)]| on_a_square(parts).1;
        // Right through, from front to back: one of the two stretches.
        let through = told(&[(Center, block([102.0, 30.0], [107.0, 70.0]))]);
        assert!(through.troubles.through);
        let at = through.pinned.unwrap();
        assert_eq!((at.x, at.y.abs()), (4_500_000, 10_000_000));
        // Round the whole wall: none of it.
        let around = told(&[(Enforced, block([80.0, 30.0], [120.0, 70.0]))]);
        assert!(around.troubles.around && around.hints.is_empty());
        // Wholly inside, it touches no wall: nothing to tell.
        let inside = told(&[(Center, block([98.0, 48.0], [102.0, 52.0]))]);
        assert_eq!(inside, Settled::default());
        // Two in one part: the first of them, and that there were more.
        let mut two = front();
        two.append(
            &block([91.0, 35.0], [95.0, 45.0]),
            &edge_mesh::Transform::IDENTITY,
        );
        let several = told(&[(Center, two)]);
        assert!(several.troubles.several && several.pinned.is_some());
        // Hollow: passed over.
        let hollow = Mesh::from_triangle_soup(
            cuboid([85.0, 35.0, 0.0], [107.0, 48.0, 5.0])
                .into_iter()
                .chain(
                    (cuboid([88.0, 37.0, 0.5], [92.0, 43.0, 4.5]).into_iter())
                        .map(|[a, b, c]| [a, c, b]),
                ),
        );
        let hollow = told(&[(Center, hollow)]);
        assert!(hollow.troubles.hollow && hollow.pinned.is_none());
    }
}
