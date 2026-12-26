//! Where the surfaces of two solids touch or cross ("Show Surface
//! Collision"; libslic3r SurfaceCollision.cpp).
//!
//! Two faces that lie on one another, facing each other, give a patch: what
//! of one lies over the other. Any other two triangles that meet give a
//! piece of a line, which crosses where each solid really reaches into the
//! other there, and else touches: the edge of a footprint, an edge resting
//! on a face.

use std::collections::{BTreeMap, HashMap};

use rayon::prelude::*;

use crate::Transform;
use crate::raycast::Tree;

type V = [f64; 3];

/// How near is touching, in mm: under what slicing tells apart, and over the
/// rounding of stored coordinates, so that faces placed on each other count
/// and a clearance of 0.1 mm never does.
const NEAR: f64 = 0.02;
/// Faces are parallel within this angle, in degrees.
const PARALLEL: f64 = 1.0;
/// Ends of pieces nearer than this are one point, in mm.
const WELD: f64 = 1e-3;
/// Points are left out where the line stays this near, in mm.
const STRAIGHT: f64 = 0.002;
/// A shorter stretch of one kind within the other takes its neighbours'
/// kind, so that the colour does not flicker, in mm.
const STRETCH: f64 = 1.0;
/// What is smaller is a point, in mm² and mm.
const LEAST_PATCH: f64 = 1e-6;
const LEAST_PIECE: f64 = 1e-6;

/// A solid as it stands: its triangles, and where they are put.
pub struct Solid<'a> {
    pub tree: &'a Tree,
    pub placed: Transform,
}

/// A line where two solids meet.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub points: Vec<V>,
    /// Whether they cross along each edge, from each point to the next; of
    /// a closed line, from the last to the first too.
    pub crossing: Vec<bool>,
    pub closed: bool,
}

/// Faces of two solids that lie on one another: where, convex, and which way
/// the face it is on looks.
#[derive(Clone, Debug, PartialEq)]
pub struct Patch {
    pub corners: Vec<V>,
    pub normal: V,
}

/// Where some solids meet.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Touching {
    pub lines: Vec<Line>,
    pub patches: Vec<Patch>,
}

/// Where two triangles meet, off one plane.
#[derive(Clone, Copy, Debug)]
struct Piece {
    ends: [V; 2],
    crossing: bool,
}

fn sub(a: V, b: V) -> V {
    std::array::from_fn(|i| a[i] - b[i])
}

fn along(a: V, b: V, by: f64) -> V {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * by)
}

fn dot(a: V, b: V) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: V, b: V) -> V {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn long(a: V) -> f64 {
    dot(a, a).sqrt()
}

fn unit(a: V) -> V {
    let long = long(a);
    if long > 0.0 { a.map(|x| x / long) } else { a }
}

/// Which way a triangle looks; none for one with no area to speak of.
fn normal(t: &[V; 3]) -> Option<V> {
    let across = cross(sub(t[1], t[0]), sub(t[2], t[0]));
    (dot(across, across) >= 1e-12).then(|| unit(across))
}

enum Met {
    Patch(Patch),
    Piece(Piece),
}

/// How two triangles meet, if they do.
fn meet(a: &[V; 3], b: &[V; 3]) -> Option<Met> {
    let (na, nb) = (normal(a)?, normal(b)?);
    // How far each one's corners are before the other's face: outside it.
    let da = a.map(|p| dot(nb, sub(p, b[0])));
    let db = b.map(|p| dot(na, sub(p, a[0])));
    let beyond = |d: &[f64; 3]| d.iter().all(|d| *d > NEAR) || d.iter().all(|d| *d < -NEAR);
    if beyond(&da) || beyond(&db) {
        return None;
    }
    let facing = dot(na, nb);
    if facing.abs() >= PARALLEL.to_radians().cos() {
        // Looking the same way is no contact: the faces beside them say
        // where the solids overlap.
        if facing > 0.0 || da.iter().chain(&db).any(|d| d.abs() > NEAR) {
            return None;
        }
        // The one on the other's plane, cut by its three edges.
        let mut corners: Vec<V> = (0..3)
            .map(|i| std::array::from_fn(|axis| a[i][axis] - da[i] * nb[axis]))
            .collect();
        for edge in 0..3 {
            let inward = unit(cross(nb, sub(b[(edge + 1) % 3], b[edge])));
            let mut kept = Vec::with_capacity(corners.len() + 1);
            for (p, q) in corners.iter().zip(corners.iter().cycle().skip(1)) {
                let (p_in, q_in) = (dot(inward, sub(*p, b[edge])), dot(inward, sub(*q, b[edge])));
                if p_in >= 0.0 {
                    kept.push(*p);
                }
                if (p_in >= 0.0) != (q_in >= 0.0) {
                    kept.push(along(*p, *q, p_in / (p_in - q_in)));
                }
            }
            corners = kept;
        }
        let sum = (corners.windows(2).skip(1)).fold([0.0; 3], |sum, pair| {
            let part = cross(sub(pair[0], corners[0]), sub(pair[1], corners[0]));
            std::array::from_fn(|i| sum[i] + part[i])
        });
        return (0.5 * dot(sum, nb).abs() > LEAST_PATCH).then_some(Met::Patch(Patch {
            corners,
            normal: nb,
        }));
    }
    // Where each meets the other's plane, corners near it being on it; then
    // what the two have in common along the line the planes meet in.
    let on = |t: &[V; 3], d: &[f64; 3]| -> Vec<V> {
        let mut out = Vec::with_capacity(4);
        for i in 0..3 {
            let j = (i + 1) % 3;
            if d[i].abs() <= NEAR {
                out.push(t[i]);
            }
            if (d[i] > NEAR && d[j] < -NEAR) || (d[i] < -NEAR && d[j] > NEAR) {
                out.push(along(t[i], t[j], d[i] / (d[i] - d[j])));
            }
        }
        out
    };
    let way = unit(cross(na, nb));
    let ends = |points: Vec<V>| -> Option<[(f64, V); 2]> {
        let by = |p: &V| (dot(way, *p), *p);
        let low = points.iter().map(by).min_by(|a, b| a.0.total_cmp(&b.0))?;
        let high = points.iter().map(by).max_by(|a, b| a.0.total_cmp(&b.0))?;
        Some([low, high])
    };
    let ([a_low, a_high], [b_low, b_high]) = (ends(on(a, &da))?, ends(on(b, &db))?);
    let low = if a_low.0 >= b_low.0 { a_low } else { b_low };
    let high = if a_high.0 <= b_high.0 { a_high } else { b_high };
    if high.0 - low.0 < LEAST_PIECE {
        return None;
    }
    let behind = |d: &[f64; 3]| d.iter().any(|d| *d < -NEAR);
    Some(Met::Piece(Piece {
        ends: [low.1, high.1],
        crossing: behind(&da) && behind(&db),
    }))
}

type Box3 = [V; 2];

fn round(points: impl IntoIterator<Item = V>, more: f64) -> Box3 {
    let none = [[f64::INFINITY; 3], [f64::NEG_INFINITY; 3]];
    let [low, high] = points.into_iter().fold(none, |[low, high], p| {
        [
            std::array::from_fn(|i| low[i].min(p[i])),
            std::array::from_fn(|i| high[i].max(p[i])),
        ]
    });
    [low.map(|at| at - more), high.map(|at| at + more)]
}

fn reach(a: &Box3, b: &Box3) -> bool {
    (0..3).all(|i| a[0][i] <= b[1][i] && b[0][i] <= a[1][i])
}

/// A box as another frame has it, a hair larger, so that rounding loses
/// nothing that touches it.
fn seen_from(of: &Box3, by: &Transform) -> Box3 {
    let corners = (0..8).map(|at| {
        by.apply(std::array::from_fn(|axis| {
            of[usize::from(at >> axis & 1 == 1)][axis]
        }))
    });
    let around = round(corners, 0.0);
    let most = (0..3)
        .map(|i| around[1][i] - around[0][i])
        .fold(0.0, f64::max);
    round(around, 1e-4 + 1e-6 * most)
}

/// Where any two of some solids touch or cross.
pub fn touching(solids: &[Solid]) -> Touching {
    let boxes: Vec<Option<Box3>> = (solids.iter())
        .map(|solid| {
            let (low, high) = solid.tree.bounds()?;
            let own = [low.map(f64::from), high.map(f64::from)];
            let corners = (0..8).map(|at| {
                let corner =
                    std::array::from_fn(|axis| own[usize::from(at >> axis & 1 == 1)][axis]);
                solid.placed.apply(corner)
            });
            Some(round(corners, NEAR))
        })
        .collect();
    let mut pairs = Vec::new();
    for (i, one) in boxes.iter().enumerate() {
        for (j, other) in boxes.iter().enumerate().skip(i + 1) {
            if let (Some(one), Some(other)) = (one, other)
                && reach(one, other)
            {
                let shared: Box3 = [
                    std::array::from_fn(|axis| one[0][axis].max(other[0][axis])),
                    std::array::from_fn(|axis| one[1][axis].min(other[1][axis])),
                ];
                pairs.push((i, j, shared));
            }
        }
    }
    let found: Vec<Touching> = (pairs.par_iter())
        .map(|&(i, j, shared)| {
            // Along the one of fewer triangles, looking into the other.
            let (a, b) = if solids[i].tree.len() > solids[j].tree.len() {
                (&solids[j], &solids[i])
            } else {
                (&solids[i], &solids[j])
            };
            pair(a, b, &shared)
        })
        .collect();
    let mut out = Touching::default();
    for own in found {
        out.lines.extend(own.lines);
        out.patches.extend(own.patches);
    }
    out
}

fn pair(a: &Solid, b: &Solid, shared: &Box3) -> Touching {
    let (Some(into_a), Some(into_b)) = (a.placed.inverse(), b.placed.inverse()) else {
        return Touching::default();
    };
    // Turned inside out by a mirroring, a triangle is taken the other way
    // round, so that it still looks outward.
    let corners = |solid: &Solid, triangle: usize| -> [V; 3] {
        let [p, q, r] = (solid.tree.corners(triangle)).map(|p| solid.placed.apply(p));
        if solid.placed.is_mirrored() {
            [p, r, q]
        } else {
            [p, q, r]
        }
    };
    let met: Vec<Vec<Met>> = (a.tree.reaching(seen_from(shared, &into_a)).par_iter())
        .map(|&triangle| {
            let own = corners(a, triangle);
            let around = round(own, NEAR);
            if !reach(&around, shared) {
                return Vec::new();
            }
            (b.tree.reaching(seen_from(&around, &into_b)).into_iter())
                .map(|other| corners(b, other))
                .filter(|other| reach(&around, &round(*other, 0.0)))
                .filter_map(|other| meet(&own, &other))
                .collect()
        })
        .collect();
    let mut pieces = Vec::new();
    let mut patches = Vec::new();
    for met in met.into_iter().flatten() {
        match met {
            Met::Patch(patch) => patches.push(patch),
            Met::Piece(piece) => pieces.push(piece),
        }
    }
    Touching {
        lines: chained(&pieces),
        patches,
    }
}

/// Points as numbers, those nearer than [`WELD`] the same one.
#[derive(Default)]
struct Welded {
    points: Vec<V>,
    cells: HashMap<[i64; 3], Vec<usize>>,
}

impl Welded {
    fn number(&mut self, p: V) -> usize {
        let cell = p.map(|at| (at / WELD).floor() as i64);
        for near in 0..27 {
            let by = [near / 9 - 1, near / 3 % 3 - 1, near % 3 - 1];
            let key: [i64; 3] = std::array::from_fn(|i| cell[i] + by[i]);
            let same = (self.cells.get(&key).into_iter().flatten())
                .find(|&&at| long(sub(self.points[at], p)) <= WELD);
            if let Some(&at) = same {
                return at;
            }
        }
        self.points.push(p);
        self.cells
            .entry(cell)
            .or_default()
            .push(self.points.len() - 1);
        self.points.len() - 1
    }
}

/// The pieces of two solids' lines put together.
fn chained(pieces: &[Piece]) -> Vec<Line> {
    let mut welded = Welded::default();
    let mut edges: Vec<(usize, usize, bool)> = Vec::new();
    let mut seen = BTreeMap::new();
    for piece in pieces {
        let [u, v] = piece.ends.map(|end| welded.number(end));
        if u == v {
            continue;
        }
        // Two pairs of triangles may find the same piece: crossing wins.
        let at = *seen.entry((u.min(v), u.max(v))).or_insert(edges.len());
        if at == edges.len() {
            edges.push((u, v, piece.crossing));
        } else {
            edges[at].2 |= piece.crossing;
        }
    }
    let points = &welded.points;
    let mut at_point = vec![Vec::new(); points.len()];
    for (at, (u, v, _)) in edges.iter().enumerate() {
        at_point[*u].push(at);
        at_point[*v].push(at);
    }
    let mut used = vec![false; edges.len()];
    let other = |edge: usize, at: usize| {
        let (u, v, _) = edges[edge];
        if u == at { v } else { u }
    };
    // From a point along edges not yet taken, straight on where they fork.
    let walk = |start: usize, first: usize, used: &mut Vec<bool>| -> Line {
        let mut line = Line {
            points: vec![points[start]],
            crossing: Vec::new(),
            closed: false,
        };
        let (mut at, mut edge) = (start, first);
        loop {
            used[edge] = true;
            let next = other(edge, at);
            line.crossing.push(edges[edge].2);
            if next == start {
                line.closed = true;
                return line;
            }
            line.points.push(points[next]);
            let way = unit(sub(points[next], points[at]));
            let on = (at_point[next].iter().filter(|&&edge| !used[edge]))
                .map(|&edge| {
                    (
                        dot(way, unit(sub(points[other(edge, next)], points[next]))),
                        edge,
                    )
                })
                .reduce(|best, one| if one.0 > best.0 { one } else { best });
            let Some((_, on)) = on else {
                return line;
            };
            (at, edge) = (next, on);
        }
    };
    let mut lines = Vec::new();
    // First from ends and forks; what is left goes round.
    for (start, own) in at_point
        .iter()
        .enumerate()
        .filter(|(_, own)| own.len() != 2)
    {
        for &edge in own {
            if !used[edge] {
                lines.push(walk(start, edge, &mut used));
            }
        }
    }
    for edge in 0..edges.len() {
        if !used[edge] {
            lines.push(walk(edges[edge].0, edge, &mut used));
        }
    }
    (lines.into_iter()).filter_map(slimmed).collect()
}

/// Stretches of one kind that are too short to show take the other.
fn steadied(crossing: &mut [bool], lengths: &[f64], closed: bool) {
    loop {
        let mut runs: Vec<(Vec<usize>, f64)> = Vec::new();
        for (at, length) in lengths.iter().enumerate() {
            match runs.last_mut() {
                Some((own, all)) if crossing[own[0]] == crossing[at] => {
                    own.push(at);
                    *all += length;
                }
                _ => runs.push((vec![at], *length)),
            }
        }
        // The last of a closed line goes on into its first.
        if closed && runs.len() > 1 && crossing[0] == crossing[crossing.len() - 1] {
            let (own, all) = runs.pop().unwrap_or_default();
            runs[0].0.extend(own);
            runs[0].1 += all;
        }
        if runs.len() < 2 {
            return;
        }
        let shortest = (runs.into_iter())
            .reduce(|best, one| if one.1 < best.1 { one } else { best })
            .filter(|(_, length)| *length < STRETCH);
        let Some((own, _)) = shortest else {
            return;
        };
        own.into_iter().for_each(|at| crossing[at] = !crossing[at]);
    }
}

fn from_line(p: V, a: V, b: V) -> f64 {
    let way = sub(b, a);
    let square = dot(way, way);
    let by = if square > 0.0 {
        (dot(sub(p, a), way) / square).clamp(0.0, 1.0)
    } else {
        0.0
    };
    long(sub(p, along(a, b, by)))
}

/// Marks the points between two that the line needs to stay where it is.
fn needed(points: &[V], first: usize, last: usize, keep: &mut [bool]) {
    let mut spans = vec![(first, last)];
    while let Some((first, last)) = spans.pop() {
        let count = points.len();
        let farthest = (first + 1..last)
            .map(|at| {
                (
                    from_line(
                        points[at % count],
                        points[first % count],
                        points[last % count],
                    ),
                    at,
                )
            })
            .reduce(|best, one| if one.0 > best.0 { one } else { best });
        if let Some((_, at)) = farthest.filter(|(off, _)| *off > STRAIGHT) {
            keep[at % count] = true;
            spans.push((first, at));
            spans.push((at, last));
        }
    }
}

/// A line without the points it does not need.
fn slimmed(mut line: Line) -> Option<Line> {
    let count = line.points.len();
    let lengths: Vec<f64> = (0..line.crossing.len())
        .map(|at| long(sub(line.points[(at + 1) % count], line.points[at])))
        .collect();
    steadied(&mut line.crossing, &lengths, line.closed);
    let mut keep = vec![false; count];
    keep[0] = true;
    if line.closed {
        // Of a loop of one kind the point farthest from the start stays too.
        let far = |at: usize| long(sub(line.points[at], line.points[0]));
        if let Some(at) = (0..count).max_by(|a, b| far(*a).total_cmp(&far(*b)).then(b.cmp(a))) {
            keep[at] = true;
        }
    } else {
        keep[count - 1] = true;
    }
    for at in 1..line.crossing.len() {
        if line.crossing[at] != line.crossing[at - 1] {
            keep[at % count] = true;
        }
    }
    let mut held: Vec<usize> = (0..count).filter(|&at| keep[at]).collect();
    if line.closed {
        held.push(held[0] + count);
    }
    for span in held.windows(2) {
        needed(&line.points, span[0], span[1], &mut keep);
    }
    let left: Vec<usize> = (0..count).filter(|&at| keep[at]).collect();
    let mut out = Line {
        points: left.iter().map(|&at| line.points[at]).collect(),
        crossing: (left.iter())
            .filter_map(|&at| line.crossing.get(at).copied())
            .collect(),
        closed: line.closed,
    };
    if out.closed && out.points.len() < 3 {
        out.closed = false;
    }
    if !out.closed {
        out.crossing.truncate(out.points.len().saturating_sub(1));
    }
    (out.points.len() > 1).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Mesh;

    fn block(low: [f32; 3], high: [f32; 3]) -> Mesh {
        Mesh::from_triangle_soup(crate::primitives::cuboid(low, high))
    }

    fn of(one: &Mesh, other: &Mesh, by: Transform) -> Touching {
        let (one, other) = (Tree::new(one), Tree::new(other));
        touching(&[
            Solid {
                tree: &one,
                placed: Transform::IDENTITY,
            },
            Solid {
                tree: &other,
                placed: by,
            },
        ])
    }

    fn length(found: &Touching, crossing: bool) -> f64 {
        (found.lines.iter())
            .flat_map(|line| {
                (line.crossing.iter().enumerate())
                    .filter(move |(_, own)| **own == crossing)
                    .map(|(at, _)| {
                        let to = line.points[(at + 1) % line.points.len()];
                        long(sub(to, line.points[at]))
                    })
            })
            .sum()
    }

    fn area(found: &Touching) -> f64 {
        (found.patches.iter())
            .map(|patch| {
                let [first, rest @ ..] = &patch.corners[..] else {
                    return 0.0;
                };
                (rest.windows(2))
                    .map(|pair| long(cross(sub(pair[0], *first), sub(pair[1], *first))) / 2.0)
                    .sum()
            })
            .sum()
    }

    const TEN: [f32; 3] = [10.0; 3];

    #[test]
    fn blocks_stood_on_each_other_touch_where_they_lie() {
        let below = block([0.0; 3], TEN);
        let above = block([0.0; 3], [4.0, 4.0, 5.0]);
        let found = of(&below, &above, Transform::translation([3.0, 3.0, 10.0]));
        assert!((area(&found) - 16.0).abs() < 1e-6, "{}", area(&found));
        assert_eq!(length(&found, true), 0.0);
        // The footprint's edge.
        assert!((length(&found, false) - 16.0).abs() < 0.01);
    }

    #[test]
    fn a_block_through_another_crosses_its_faces() {
        let one = block([0.0; 3], TEN);
        let other = block([0.0; 3], [2.0, 2.0, 30.0]);
        let found = of(&one, &other, Transform::translation([4.0, 4.0, -10.0]));
        assert!(found.patches.is_empty());
        assert_eq!(length(&found, false), 0.0);
        assert!((length(&found, true) - 16.0).abs() < 1e-6);
        assert_eq!(found.lines.len(), 2);
        // Where a loop starts stays in it, on a side or not.
        for line in &found.lines {
            assert!(line.closed && line.points.len() <= 5, "{line:?}");
            for (x, y) in [(4.0, 4.0), (6.0, 4.0), (6.0, 6.0), (4.0, 6.0)] {
                let corner = [x, y, line.points[0][2]];
                assert!((line.points.iter()).any(|point| long(sub(*point, corner)) < 1e-6));
            }
        }
    }

    #[test]
    fn what_is_apart_does_not_touch() {
        let one = block([0.0; 3], TEN);
        let far = of(&one, &one, Transform::translation([10.1, 0.0, 0.0]));
        assert_eq!(far, Touching::default());
        // A mirrored solid still looks outward.
        let mut turned = Transform::scaling(1.0);
        turned.rows[0][0] = -1.0;
        let beside = of(&one, &one, turned);
        assert!((area(&beside) - 100.0).abs() < 1e-6, "{}", area(&beside));
        assert_eq!(length(&beside, true), 0.0);
    }

    #[test]
    fn a_short_stretch_takes_the_kind_around_it() {
        let mut crossing = [true, false, true, true];
        steadied(&mut crossing, &[5.0, 0.4, 5.0, 5.0], false);
        assert_eq!(crossing, [true; 4]);
        let mut crossing = [true, false, false, true];
        steadied(&mut crossing, &[0.3, 5.0, 5.0, 0.3], true);
        assert_eq!(crossing, [false; 4]);
    }
}
