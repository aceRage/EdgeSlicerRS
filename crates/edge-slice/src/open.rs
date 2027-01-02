//! Outlines whose pieces do not meet, joined into closed ones.
//!
//! A plane cuts a mesh with a hole, a seam that is off, a triangle turned
//! round or corners that are not shared into pieces that end where the
//! mesh does. This is what the reference makes of them
//! (TriangleMeshSlicer.cpp `make_loops`): pieces that end on one edge or
//! corner of the mesh are joined first (`chain_open_polylines_exact`),
//! then each to the nearest end, the smallest gaps first and up to
//! [`LARGEST_GAP`] (`chain_open_polylines_close_gaps`); both first keeping
//! the way the pieces run, then turning them round where that is what fits
//! and carrying each on at both its ends. The longest piece goes first. An
//! outline of pieces that ran both ways is an outer one or a hole by where
//! it lies and by what most of its triangles say (`orient_patched_loops`).
//! Of two that are as good the one met first in the mesh's own order is
//! taken, where the reference leaves it to its sort, its hash table and the
//! order its threads finished in.
//!
//! One thing is done otherwise: a join on an edge inside a flat face leaves
//! no point there, as nowhere else on the outline ([`crate::flat`]).

use edge_geom::{Point2, Polygon, scaled};
use rustc_hash::{FxHashMap, FxHashSet};

/// The widest gap that is closed, in mm (`make_loops`, `max_gap`). Two
/// ends this far apart or farther are not joined.
pub const LARGEST_GAP: f64 = 2.0;

/// Ends no farther apart than this, in mm, are one point worked out from
/// two sides (`EPSILON`): a corner's copies are numbered differently, and so
/// rounded differently, by a unit or two.
const SAME_SPOT: f64 = 1e-4;

/// The gaps closed in turn (`max_gaps`): ends that touch are joined,
/// whichever way their triangles face, before anything is joined across a
/// real gap.
const GAPS: [f64; 7] = [SAME_SPOT, 0.001, 0.01, 0.1, 0.5, 1.0, LARGEST_GAP];

/// How much of a piece's length its closing step may be for it to be
/// closed while there is another to carry on with, or a wider gap to try.
const CLOSING_SHARE: f64 = 0.3;

/// A piece of an outline, with the solid on its left.
#[derive(Clone, Debug)]
pub(crate) struct Piece {
    /// The mesh's edge or corner it starts on, and the one it ends on.
    pub start: u64,
    pub end: u64,
    /// At least its two ends.
    pub points: Vec<Point2>,
}

/// One end of a piece: which, and whether it is the start.
type End = (u32, bool);

/// Joins `pieces` into closed outlines, added to `closed`, and returns
/// how many could not be. An end on an edge in `flat` is no corner of the
/// model.
pub(crate) fn join(pieces: Vec<Piece>, flat: &FxHashSet<u64>, closed: &mut Vec<Polygon>) -> usize {
    let mut joining = Joining {
        lengths: pieces.iter().map(|piece| length(&piece.points)).collect(),
        used: vec![false; pieces.len()],
        turned: vec![0.0; pieces.len()],
        patched: Vec::new(),
        pieces,
    };
    joining.on_the_mesh(flat, closed, false);
    joining.on_the_mesh(flat, closed, true);
    for gap in GAPS {
        if joining.used.iter().all(|used| *used) {
            break;
        }
        joining.across_gaps(closed, gap, false);
        joining.across_gaps(closed, gap, true);
    }
    settle(closed, std::mem::take(&mut joining.patched));
    // A leftover with no extent is a corner the plane only touched.
    let spot = scaled(SAME_SPOT) as f64;
    (joining.pieces.iter().zip(&joining.used))
        .filter(|(piece, used)| !**used && length(&piece.points) > spot)
        .count()
}

struct Joining {
    pieces: Vec<Piece>,
    /// Each piece's length, in units.
    lengths: Vec<f64>,
    /// Closed, or part of another.
    used: Vec<bool>,
    /// How much of each piece's length runs against the triangles it was cut
    /// from (`turned_length`).
    turned: Vec<f64>,
    /// The outlines closed of pieces that ran both ways: which, and the
    /// share of its length that was turned round (`PatchedLoop`).
    patched: Vec<(usize, f64)>,
}

/// Turns each outline that was put together of pieces that ran both ways
/// into an outer one or a hole (`orient_patched_loops`). Outside all
/// material there are no holes. Inside it most of the triangles say, and
/// where they do not agree it is a hole.
fn settle(closed: &mut [Polygon], mut patched: Vec<(usize, f64)>) {
    if patched.is_empty() {
        return;
    }
    let mut areas: Vec<f64> = closed.iter().map(Polygon::signed_area_mm2).collect();
    // The largest first, so that what is round an outline is settled.
    patched.sort_by(|a, b| areas[b.0].abs().total_cmp(&areas[a.0].abs()));
    for (own, turned) in patched {
        let at = closed[own].points[0];
        let round: i32 = (closed.iter().enumerate())
            .filter(|(other, polygon)| {
                *other != own && areas[*other].abs() > areas[own].abs() && holds(polygon, at)
            })
            .map(|(other, _)| if areas[other] > 0.0 { 1 } else { -1 })
            .sum();
        let outer = round <= 0
            || (turned < 0.25 && areas[own] > 0.0)
            || (turned > 0.75 && areas[own] < 0.0);
        if outer != (areas[own] > 0.0) {
            closed[own].points.reverse();
            areas[own] = -areas[own];
        }
    }
}

/// Whether `at` is inside `polygon`, its border left out.
fn holds(polygon: &Polygon, at: Point2) -> bool {
    let mut inside = false;
    let points = &polygon.points;
    for (i, &b) in points.iter().enumerate() {
        let a = points[(i + points.len() - 1) % points.len()];
        let [ax, ay] = [i128::from(a.x - at.x), i128::from(a.y - at.y)];
        let [bx, by] = [i128::from(b.x - at.x), i128::from(b.y - at.y)];
        let side = ax * by - ay * bx;
        if side == 0 && ax * bx <= 0 && ay * by <= 0 {
            return false;
        }
        if (ay > 0) != (by > 0) && (side > 0) == (by > ay) {
            inside = !inside;
        }
    }
    inside
}

impl Joining {
    /// What is left, the longest first (`open_polylines_sorted`).
    fn longest_first(&self) -> Vec<u32> {
        let mut order: Vec<u32> = (0..self.pieces.len() as u32)
            .filter(|&at| !self.used[at as usize])
            .collect();
        order.sort_by(|&a, &b| self.lengths[b as usize].total_cmp(&self.lengths[a as usize]));
        order
    }

    /// Puts the piece `next` is an end of after piece `at`, from that end
    /// on. A point both have is kept once, or not at all if it is no
    /// corner of the model.
    fn carry_on(&mut self, at: u32, (next, from_start): End, corner: bool) {
        let (length, turned) = (self.lengths[next as usize], self.turned[next as usize]);
        self.lengths[at as usize] += length;
        self.turned[at as usize] += if from_start { turned } else { length - turned };
        let mut more = std::mem::take(&mut self.pieces[next as usize].points);
        if !from_start {
            more.reverse();
        }
        let points = &mut self.pieces[at as usize].points;
        let same = more.first() == points.last();
        if same && !corner {
            points.pop();
        }
        points.extend_from_slice(&more[usize::from(same)..]);
        self.used[next as usize] = true;
    }

    /// Turns piece `at` round, so that it is carried on at its other end.
    fn turn(&mut self, at: u32) {
        let own = at as usize;
        let piece = &mut self.pieces[own];
        piece.points.reverse();
        std::mem::swap(&mut piece.start, &mut piece.end);
        self.turned[own] = self.lengths[own] - self.turned[own];
    }

    /// Piece `at` as an outline. One put together from pieces that ran
    /// both ways does not say which side the solid is on ([`settle`]).
    fn close(&mut self, at: u32, closed: &mut Vec<Polygon>) {
        let own = at as usize;
        self.used[own] = true;
        let mut points = std::mem::take(&mut self.pieces[own].points);
        points.dedup();
        if points.len() < 3 {
            return;
        }
        if self.turned[own] > 0.0 && self.lengths[own] > 0.0 {
            (self.patched).push((closed.len(), self.turned[own] / self.lengths[own]));
        }
        closed.push(Polygon { points });
    }

    /// Joins pieces that end on the same edge or corner of the mesh.
    fn on_the_mesh(&mut self, flat: &FxHashSet<u64>, closed: &mut Vec<Polygon>, turned: bool) {
        let order = self.longest_first();
        if order.is_empty() {
            return;
        }
        let mut ends: FxHashMap<u64, Vec<End>> = FxHashMap::default();
        for (at, piece) in self.pieces.iter().enumerate() {
            if self.used[at] {
                continue;
            }
            ends.entry(piece.start).or_default().push((at as u32, true));
            if turned {
                ends.entry(piece.end).or_default().push((at as u32, false));
            }
        }
        for at in order {
            let own = at as usize;
            if self.used[own] {
                continue;
            }
            self.used[own] = true;
            // Round a corner of the mesh and back to it.
            if self.pieces[own].start == self.pieces[own].end {
                self.close(at, closed);
                continue;
            }
            // Where pieces may be turned it is carried on at both its ends.
            let mut other_end = turned;
            loop {
                let meets = self.pieces[own].end;
                let next = (ends.get(&meets).into_iter().flatten())
                    .find(|(piece, _)| !self.used[*piece as usize])
                    .copied();
                let Some(next) = next else {
                    if std::mem::take(&mut other_end) {
                        let (start, end) = (self.pieces[own].start, self.pieces[own].end);
                        self.turn(at);
                        for (spot, was) in [(start, true), (end, false)] {
                            if let Some(held) = (ends.get_mut(&spot))
                                .and_then(|ends| ends.iter_mut().find(|end| **end == (at, was)))
                            {
                                held.1 = !was;
                            }
                        }
                        continue;
                    }
                    self.used[own] = false;
                    break;
                };
                let far = &self.pieces[next.0 as usize];
                let (far, far_end) = if next.1 {
                    (far.end, (next.0, false))
                } else {
                    (far.start, (next.0, true))
                };
                self.carry_on(at, next, !flat.contains(&meets));
                self.pieces[own].end = far;
                if turned {
                    // It now ends where the other did.
                    if let Some(there) = (ends.get_mut(&far))
                        .and_then(|ends| ends.iter_mut().find(|end| **end == far_end))
                    {
                        *there = (at, false);
                    }
                    if let Some(old) = ends.get_mut(&meets) {
                        old.retain(|end| *end != (at, false) || far == meets);
                    }
                }
                if self.pieces[own].start == far {
                    let points = &mut self.pieces[own].points;
                    if points.len() > 1 && points.first() == points.last() {
                        points.pop();
                        if flat.contains(&far) {
                            points.remove(0);
                        }
                    }
                    self.close(at, closed);
                    break;
                }
            }
        }
    }

    /// Joins each piece to the nearest one less than `gap` mm away.
    fn across_gaps(&mut self, closed: &mut Vec<Polygon>, gap: f64, turned: bool) {
        let order = self.longest_first();
        if order.is_empty() {
            return;
        }
        let widest = gap == LARGEST_GAP;
        let reach = scaled(gap) as f64;
        let mut near = Near::new(reach, self, &order, turned);
        for &at in &order {
            let own = at as usize;
            if self.used[own] {
                continue;
            }
            // Out of the search while it grows: its end moves.
            near.remove(self, (at, true));
            if turned {
                near.remove(self, (at, false));
            }
            self.used[own] = true;
            let mut other_end = turned;
            loop {
                let points = &self.pieces[own].points;
                let (first, last) = (points[0], points[points.len() - 1]);
                let next = near.nearest(self, last);
                let apart = distance2(first, last);
                // Always to the nearest end, its own start too; two points go
                // round nothing and wait for another.
                let mut closes = points.len() > 2
                    && apart < reach * reach
                    && next.is_none_or(|(_, other)| apart <= other);
                if closes && (next.is_some() || !widest) {
                    closes = apart.sqrt() < CLOSING_SHARE * self.lengths[own];
                }
                if closes {
                    if apart == 0.0 {
                        self.pieces[own].points.pop();
                    }
                    self.close(at, closed);
                    break;
                }
                let Some((next, _)) = next else {
                    if std::mem::take(&mut other_end) {
                        self.turn(at);
                        continue;
                    }
                    self.used[own] = false;
                    near.insert(self, (at, true));
                    if turned {
                        near.insert(self, (at, false));
                    }
                    break;
                };
                near.remove(self, (next.0, true));
                if turned {
                    near.remove(self, (next.0, false));
                }
                self.carry_on(at, next, true);
            }
        }
    }

    /// Where an end is.
    fn spot(&self, (at, start): End) -> Point2 {
        let points = &self.pieces[at as usize].points;
        if start {
            points[0]
        } else {
            points[points.len() - 1]
        }
    }
}

/// The ends of pieces by where they are, for the nearest to a point
/// (`ClosestPointInRadiusLookup`). A file can have hundreds of thousands
/// of ends in one layer, most with a neighbour a unit away, so squares of
/// several sizes are kept, each made when it is first looked in, and the
/// small ones are looked in first.
struct Near {
    reach: f64,
    /// Each piece's place among the longest, which decides between two
    /// that are as near.
    rank: Vec<u32>,
    /// Every end that is looked for, of used pieces too.
    listed: Vec<End>,
    grids: Vec<Grid>,
}

struct Grid {
    /// A square's side is two to this many units.
    bits: u32,
    squares: Option<FxHashMap<(i64, i64), Vec<End>>>,
}

impl Grid {
    fn square(&self, spot: Point2) -> (i64, i64) {
        (spot.x >> self.bits, spot.y >> self.bits)
    }
}

impl Near {
    fn new(reach: f64, joining: &Joining, order: &[u32], turned: bool) -> Near {
        let mut rank = vec![0; joining.pieces.len()];
        let mut listed = Vec::with_capacity(order.len() * 2);
        for (place, &at) in order.iter().enumerate() {
            rank[at as usize] = place as u32;
            listed.push((at, true));
            if turned {
                listed.push((at, false));
            }
        }
        // The largest square is at least twice the reach across, so the
        // four round a point hold all within reach of it.
        let widest = (2.0 * reach).log2().ceil() as u32;
        let mut bits = 8;
        let mut grids = Vec::new();
        while bits < widest {
            grids.push(Grid {
                bits,
                squares: None,
            });
            bits += 7;
        }
        grids.push(Grid {
            bits: widest,
            squares: None,
        });
        Near {
            reach,
            rank,
            listed,
            grids,
        }
    }

    fn insert(&mut self, joining: &Joining, end: End) {
        let spot = joining.spot(end);
        for grid in &mut self.grids {
            let square = grid.square(spot);
            if let Some(squares) = &mut grid.squares {
                squares.entry(square).or_default().push(end);
            }
        }
    }

    fn remove(&mut self, joining: &Joining, end: End) {
        let spot = joining.spot(end);
        for grid in &mut self.grids {
            let square = grid.square(spot);
            if let Some(ends) = (grid.squares.as_mut()).and_then(|squares| squares.get_mut(&square))
                && let Some(at) = ends.iter().position(|other| *other == end)
            {
                ends.swap_remove(at);
            }
        }
    }

    /// The end nearest to `spot`, less than the reach away, of a piece
    /// that is not used, and the square of how far it is.
    fn nearest(&mut self, joining: &Joining, spot: Point2) -> Option<(End, f64)> {
        let last = self.grids.len() - 1;
        for (level, grid) in self.grids.iter_mut().enumerate() {
            let bits = grid.bits;
            if grid.squares.is_none() {
                let mut squares: FxHashMap<(i64, i64), Vec<End>> = FxHashMap::default();
                for &end in &self.listed {
                    if !joining.used[end.0 as usize] {
                        let square = grid.square(joining.spot(end));
                        squares.entry(square).or_default().push(end);
                    }
                }
                grid.squares = Some(squares);
            }
            let squares = grid.squares.as_ref()?;
            // The four squares round the corner nearest to the point hold
            // all within half a side of it.
            let half = 1i64 << (bits - 1);
            let sure = if level == last {
                self.reach
            } else {
                (half as f64).min(self.reach)
            };
            let (x, y) = ((spot.x + half) >> bits, (spot.y + half) >> bits);
            let mut best: Option<(f64, u32, bool, End)> = None;
            for square in [(x - 1, y - 1), (x, y - 1), (x - 1, y), (x, y)] {
                for &end in squares.get(&square).into_iter().flatten() {
                    if joining.used[end.0 as usize] {
                        continue;
                    }
                    let apart = distance2(spot, joining.spot(end));
                    if apart >= sure * sure {
                        continue;
                    }
                    let found = (apart, self.rank[end.0 as usize], !end.1, end);
                    if best
                        .is_none_or(|best| (found.0, found.1, found.2) < (best.0, best.1, best.2))
                    {
                        best = Some(found);
                    }
                }
            }
            if let Some((apart, .., end)) = best {
                return Some((end, apart));
            }
        }
        None
    }
}

fn distance2(a: Point2, b: Point2) -> f64 {
    let (x, y) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
    x * x + y * y
}

/// In units.
fn length(points: &[Point2]) -> f64 {
    (points.windows(2))
        .map(|step| distance2(step[0], step[1]).sqrt())
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: f64, y: f64) -> Point2 {
        Point2::from_mm(x, y)
    }

    /// A piece between two edges of a mesh.
    fn piece(start: u64, end: u64, points: &[(f64, f64)]) -> Piece {
        Piece {
            start,
            end,
            points: points.iter().map(|&(x, y)| at(x, y)).collect(),
        }
    }

    /// What `pieces` are joined into, and how many are left.
    fn joined(pieces: Vec<Piece>, flat: &[u64]) -> (Vec<Vec<Point2>>, usize) {
        let mut closed = Vec::new();
        let left = join(pieces, &flat.iter().copied().collect(), &mut closed);
        (closed.into_iter().map(|p| p.points).collect(), left)
    }

    fn points(of: &[(f64, f64)]) -> Vec<Point2> {
        of.iter().map(|&(x, y)| at(x, y)).collect()
    }

    fn area(points: &[Point2]) -> f64 {
        let points = points.to_vec();
        Polygon { points }.signed_area_mm2()
    }

    #[test]
    fn pieces_that_end_on_one_edge_of_the_mesh_are_joined_there() {
        // A square met from its middle: the first piece runs from edge 5
        // to edge 9, the second back to where the first began.
        let first = piece(5, 9, &[(5.0, 0.0), (10.0, 0.0), (10.0, 10.0)]);
        let second = piece(9, 5, &[(10.0, 10.0), (0.0, 10.0), (0.0, 0.0), (5.0, 0.0)]);
        let square = [
            (10.0, 10.0),
            (0.0, 10.0),
            (0.0, 0.0),
            (5.0, 0.0),
            (10.0, 0.0),
        ];
        // The longer goes first.
        let (closed, left) = joined(vec![first.clone(), second.clone()], &[]);
        assert_eq!((closed, left), (vec![points(&square)], 0));
        // Edge 5 is inside a flat side: no corner there, as where a whole
        // outline is met.
        let (closed, left) = joined(vec![first, second], &[5]);
        let corners = [(10.0, 10.0), (0.0, 10.0), (0.0, 0.0), (10.0, 0.0)];
        assert_eq!((closed, left), (vec![points(&corners)], 0));
    }

    #[test]
    fn a_piece_of_triangles_turned_round_is_turned_back() {
        // Both pieces run from edge 1 to edge 2.
        let long = piece(1, 2, &[(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)]);
        let turned = piece(1, 2, &[(0.0, 0.0), (0.0, 5.0), (0.0, 10.0)]);
        let square = [
            (0.0, 0.0),
            (10.0, 0.0),
            (10.0, 10.0),
            (0.0, 10.0),
            (0.0, 5.0),
        ];
        let (closed, left) = joined(vec![turned.clone(), long.clone()], &[]);
        assert_eq!((closed, left), (vec![points(&square)], 0));
        // Most of it turned round: the outline is an outer one all the same.
        let mut back = long;
        back.points.reverse();
        (back.start, back.end) = (2, 1);
        let mut other = turned;
        other.points.reverse();
        (other.start, other.end) = (2, 1);
        let (closed, left) = joined(vec![back, other], &[]);
        assert_eq!((closed.len(), left), (1, 0));
        assert_eq!(area(&closed[0]), 100.0);
    }

    #[test]
    fn a_gap_is_closed_under_two_millimetres_and_not_from_there() {
        // An open box, its last side short of the first by the gap.
        let short_by = |gap: f64| {
            let side = [
                (0.0, 0.0),
                (10.0, 0.0),
                (10.0, 10.0),
                (0.0, 10.0),
                (0.0, gap),
            ];
            joined(vec![piece(1, 2, &side)], &[])
        };
        let (closed, left) = short_by(1.999_999);
        assert_eq!((closed.len(), left), (1, 0));
        // Both ends stay, with a straight step between them.
        assert_eq!(closed[0].len(), 5);
        assert!((area(&closed[0]) - 100.0).abs() < 1e-9);
        assert_eq!(short_by(2.0), (vec![], 1));
        // Between two pieces the same, whichever way the second runs.
        let two = |gap: f64, turned: bool| {
            let half = [(0.0, 0.0), (20.0, 0.0), (20.0, 10.0)];
            let mut other = [(20.0, 10.0 + gap), (0.0, 10.0 + gap), (0.0, gap)];
            if turned {
                other.reverse();
            }
            joined(vec![piece(1, 2, &half), piece(3, 4, &other)], &[])
        };
        for turned in [false, true] {
            let (closed, left) = two(1.9, turned);
            assert_eq!((closed.len(), left), (1, 0), "{turned}");
            assert!((area(&closed[0]) - 238.0).abs() < 1e-6, "{turned}");
            assert_eq!(two(2.1, turned), (vec![], 2), "{turned}");
        }
    }

    #[test]
    fn a_piece_is_carried_on_to_the_nearest_end() {
        // Two squares 1.2 mm apart, each in two halves that miss one
        // another by 0.5 mm in the sides that face the other square.
        let pieces = vec![
            piece(1, 2, &[(10.0, 5.5), (10.0, 10.0), (0.0, 10.0), (0.0, 5.0)]),
            piece(3, 4, &[(0.0, 5.0), (0.0, 0.0), (10.0, 0.0), (10.0, 5.0)]),
            piece(5, 6, &[(11.2, 5.0), (11.2, 0.0), (21.2, 0.0), (21.2, 5.0)]),
            piece(
                7,
                8,
                &[(21.2, 5.0), (21.2, 10.0), (11.2, 10.0), (11.2, 5.5)],
            ),
        ];
        let (closed, left) = joined(pieces, &[]);
        assert_eq!((closed.len(), left), (2, 0));
        for outline in &closed {
            assert!((area(outline) - 100.0).abs() < 1e-6, "{}", area(outline));
        }
    }

    #[test]
    fn steps_that_share_no_edge_are_joined_where_they_meet() {
        // A circle of 1 mm radius in 60 steps, none sharing an edge with
        // the next, every other one's start a unit off, given out of
        // order. Each step is far shorter than the gap that is closed.
        let count = 60u64;
        let on = |i: u64, off: i64| {
            let turn = std::f64::consts::TAU * (i % count) as f64 / count as f64;
            let mut spot = at(turn.cos(), turn.sin());
            spot.x += off;
            spot
        };
        let pieces: Vec<Piece> = (0..count)
            .map(|i| i * 7 % count)
            .map(|i| Piece {
                start: 2 * i,
                end: 2 * i + 1,
                points: vec![on(i, (i % 2) as i64), on(i + 1, 0)],
            })
            .collect();
        let (closed, left) = joined(pieces, &[]);
        assert_eq!((closed.len(), left), (1, 0));
        let whole = 30.0 * (std::f64::consts::TAU / 60.0).sin();
        assert!((area(&closed[0]) - whole).abs() < 1e-4);
    }

    #[test]
    fn a_step_alone_is_left_over_and_a_touch_is_not() {
        let alone = piece(1, 2, &[(0.0, 0.0), (0.5, 0.0)]);
        assert_eq!(joined(vec![alone], &[]), (vec![], 1));
        let touch = piece(3, 4, &[(0.0, 0.0), (0.0, 0.0)]);
        assert_eq!(joined(vec![touch], &[]), (vec![], 0));
    }
}
