//! A mesh as flat faces: neighbours in one plane are one face with its
//! holes, a straight run of sides is one edge, and every edge is shared by
//! the two faces beside it. What the reference's `mesh_to_brep` does
//! (`src/libslic3r/BRep/MeshToBRep.cpp`), by its rules: a closed piece is a
//! solid, one that faces inward is a cavity of the solid around it or, with
//! none around it, is turned over, and an open piece is a surface.
//!
//! **Differs** on purpose, where the reference makes an open surface or a
//! face that is not flat of a mesh that gives no reason for it:
//! - Where more than two triangles meet in a side (two boxes that touch
//!   along an edge), each is joined with the one across the material from
//!   it. The reference calls all of it open.
//! - A triangle without width is a part of the face beside it, and so is one
//!   thinner than what counts as one point unless it is folded back. The
//!   reference leaves out the first kind, which opens the surface there, and
//!   gives the second a face of its own.
//! - Every corner of a face is in its plane, as near as what counts as one
//!   point. The reference asks that of the first corner of each triangle
//!   alone, so the others may stand off by a 570th of its length.

use std::sync::atomic::{AtomicBool, Ordering};

use edge_mesh::{Mesh, raycast};
use rayon::prelude::*;
use rustc_hash::FxHashMap;

use super::WriteError;
use crate::math::{P3, cross, distance, dot, length, plus, sub, times, unit};

/// Neighbours whose directions differ by less may be one face, in degrees
/// (`MeshToBRepParams::merge_angle_deg`), and by more where the precision of
/// the corners leaves more open.
const ONE_PLANE: f64 = 0.1;

const NONE: u32 = u32::MAX;

/// A flat face: its plane, and its borders as edges, each with whether it
/// runs the way the edge does. The outer border is first.
#[derive(Clone, Debug)]
pub struct Flat {
    pub origin: P3,
    pub normal: P3,
    pub borders: Vec<Vec<(u32, bool)>>,
}

/// One solid, its first shell the outer one and the others its cavities, or
/// one open surface.
#[derive(Clone, Debug, Default)]
pub struct Piece {
    pub points: Vec<P3>,
    /// Each edge's two points.
    pub edges: Vec<[u32; 2]>,
    pub shells: Vec<Vec<Flat>>,
    pub open: bool,
}

/// A mesh as flat faces, and what was found on the way.
#[derive(Clone, Debug, Default)]
pub struct Flattened {
    pub pieces: Vec<Piece>,
    /// What counts as one point, in millimetres.
    pub tolerance: f64,
    /// Sides only one triangle has.
    pub open_sides: usize,
    /// Sides more than two triangles share and that do not pair up.
    pub crowded_sides: usize,
    /// Sides two triangles share and run along the same way.
    pub flipped_sides: usize,
    /// Closed pieces that were inside out.
    pub turned: usize,
}

/// Points that share a cell of the size of what counts as one point are one
/// (at its first place), and triangles that are left with two corners or
/// fewer are gone, and so are two that became each other's backs.
fn weld(points: &[P3], triangles: &[[u32; 3]]) -> (Vec<P3>, Vec<[u32; 3]>, f64) {
    let far = points.iter().flatten().fold(0.0f64, |m, v| m.max(v.abs()));
    let tolerance = (4.0 * f64::from(f32::EPSILON) * far).max(1e-4);
    let mut cells: FxHashMap<[i64; 3], u32> = FxHashMap::default();
    let mut kept: Vec<P3> = Vec::new();
    let to: Vec<u32> = (points.iter())
        .map(|p| {
            let cell = p.map(|v| (v / tolerance).round() as i64);
            *cells.entry(cell).or_insert_with(|| {
                kept.push(*p);
                kept.len() as u32 - 1
            })
        })
        .collect();
    let mut all: Vec<[u32; 3]> = (triangles.iter())
        .map(|t| t.map(|i| to[i as usize]))
        .filter(|t| t[0] != t[1] && t[1] != t[2] && t[2] != t[0])
        .collect();
    // By its corners in order, and whether it runs that way.
    let key = |t: &[u32; 3]| {
        let first = (0..3).min_by_key(|k| t[*k]).unwrap_or(0);
        let [a, b, c] = [0, 1, 2].map(|k| t[(first + k) % 3]);
        ([a, b.min(c), b.max(c)], b < c)
    };
    let mut ways: FxHashMap<[u32; 3], [u32; 2]> = FxHashMap::default();
    for t in &all {
        let (corners, way) = key(t);
        ways.entry(corners).or_default()[usize::from(way)] += 1;
    }
    for both in ways.values_mut() {
        *both = [both[0].min(both[1]); 2];
    }
    all.retain(|t| {
        let (corners, way) = key(t);
        let left = ways.get_mut(&corners).map(|w| &mut w[usize::from(way)]);
        !left.is_some_and(|left| {
            let back = *left > 0;
            *left -= u32::from(back);
            back
        })
    });
    (kept, all, tolerance)
}

/// The welded triangles. Side `3 t + k` runs from corner `k` of triangle
/// `t` to the next.
struct Surface {
    points: Vec<P3>,
    triangles: Vec<[u32; 3]>,
    /// The side that runs back along each, `NONE` at an opening.
    twin: Vec<u32>,
}

struct Plane {
    origin: P3,
    normal: P3,
    /// The face in it is thinner than what counts as one point.
    thin: bool,
}

fn next(side: u32) -> u32 {
    side - side % 3 + (side + 1) % 3
}

impl Surface {
    fn at(&self, point: u32) -> P3 {
        self.points[point as usize]
    }
    fn from(&self, side: u32) -> u32 {
        self.triangles[side as usize / 3][side as usize % 3]
    }
    fn to(&self, side: u32) -> u32 {
        self.from(next(side))
    }
    fn corners(&self, triangle: usize) -> [P3; 3] {
        self.triangles[triangle].map(|v| self.at(v))
    }
    /// Across the triangle's plane, twice its area long.
    fn across(&self, triangle: usize) -> P3 {
        let [a, b, c] = self.corners(triangle);
        cross(sub(b, a), sub(c, a))
    }
    fn volume(&self, triangles: &[usize]) -> f64 {
        (triangles.iter())
            .map(|&t| {
                let [a, b, c] = self.corners(t);
                dot(a, cross(b, c)) / 6.0
            })
            .sum()
    }
    fn bounds(&self, triangles: &[usize]) -> [P3; 2] {
        let mut b = [[f64::MAX; 3], [f64::MIN; 3]];
        for p in triangles.iter().flat_map(|&t| self.corners(t)) {
            for i in 0..3 {
                b[0][i] = b[0][i].min(p[i]);
                b[1][i] = b[1][i].max(p[i]);
            }
        }
        b
    }

    /// Finds the side that runs back along each.
    fn join(&mut self, found: &mut Flattened) {
        let count = self.triangles.len() as u32 * 3;
        let mut sides: Vec<(u32, u32, u32)> = (0..count)
            .into_par_iter()
            .map(|s| {
                let (a, b) = (self.from(s), self.to(s));
                (a.min(b), a.max(b), s)
            })
            .collect();
        sides.par_sort_unstable();
        let mut twin = vec![NONE; count as usize];
        let mut pair = |a: u32, b: u32| {
            twin[a as usize] = b;
            twin[b as usize] = a;
        };
        for same in sides.chunk_by(|a, b| (a.0, a.1) == (b.0, b.1)) {
            match *same {
                [_] => found.open_sides += 1,
                [(a, _, s), (_, _, t)] => {
                    if (self.from(s) == a) != (self.from(t) == a) {
                        pair(s, t);
                    } else {
                        found.flipped_sides += 1;
                    }
                }
                _ => {
                    let pairs = self.pairs(same);
                    found.crowded_sides += usize::from(pairs.len() * 2 < same.len());
                    for (s, t) in pairs {
                        pair(s, t);
                    }
                }
            }
        }
        self.twin = twin;
    }

    /// Of the sides along one line, those with material between them. Round
    /// the line, leftward as seen against it, material begins at a triangle
    /// that runs back along the line and ends at one that runs along it.
    fn pairs(&self, same: &[(u32, u32, u32)]) -> Vec<(u32, u32)> {
        let (from, to, _) = same[0];
        let start = self.at(from);
        let Some(axis) = unit(sub(self.at(to), start)) else {
            return Vec::new();
        };
        let [x, y] = along(axis);
        let mut round: Vec<(f64, bool, u32)> = (same.iter())
            .map(|&(_, _, side)| {
                let off = sub(self.at(self.from(next(next(side)))), start);
                let turn = dot(off, y).atan2(dot(off, x));
                (turn, self.from(side) != from, side)
            })
            .collect();
        // Of two at one place the end comes first: what ends there and what
        // begins there are two bodies.
        round.sort_by(|a, b| a.0.total_cmp(&b.0).then((a.1, a.2).cmp(&(b.1, b.2))));
        let mut begun: Vec<u32> = Vec::new();
        let mut pairs = Vec::new();
        let mut done = vec![false; round.len()];
        // Twice round: what begins before the first turn may end after it.
        for at in (0..round.len()).chain(0..round.len()) {
            let (_, begins, side) = round[at];
            if done[at] {
                continue;
            }
            if begins {
                if !begun.contains(&side) {
                    begun.push(side);
                }
            } else if let Some(other) = begun.pop() {
                pairs.push((side, other));
                done[at] = true;
                if let Some(k) = round.iter().position(|r| r.2 == other) {
                    done[k] = true;
                }
            }
        }
        pairs
    }

    /// Which face each triangle is of, and the faces' planes.
    fn faces(
        &self,
        tolerance: f64,
        stop: &AtomicBool,
    ) -> Result<(Vec<u32>, Vec<Plane>), WriteError> {
        struct Lie {
            area: f64,
            normal: P3,
            /// Without width: in any plane its corners are in.
            sliver: bool,
            /// Thinner than what counts as one point.
            thin: bool,
            /// The cosine of how far a plane it is in may lean off it.
            near: f64,
        }
        // How far off a corner in single precision may be, both ways.
        let far = (self.points.as_flattened().iter()).fold(0.0f64, |m, v| m.max(v.abs()));
        let unsure = 2.0 * f64::from(f32::EPSILON) * far;
        let lies: Vec<Lie> = (0..self.triangles.len())
            .into_par_iter()
            .map(|t| {
                let [a, b, c] = self.corners(t);
                let across = self.across(t);
                let long = (distance(a, b)).max(distance(b, c)).max(distance(c, a));
                let area = length(across);
                let sliver = area < 2e-9 * long * long;
                let thin = sliver || area < tolerance * long;
                let normal = if sliver { None } else { unit(across) };
                Lie {
                    area,
                    normal: normal
                        .unwrap_or_else(|| along(unit(sub(b, a)).unwrap_or([1.0, 0.0, 0.0]))[0]),
                    sliver,
                    thin,
                    // The narrower it is, the less its corners say of it. One
                    // that is thin only may not be folded back.
                    near: if thin {
                        0.0
                    } else {
                        (ONE_PLANE.to_radians() + unsure * long / area).cos()
                    },
                }
            })
            .collect();
        // The largest first: its direction is the surest.
        let mut order: Vec<usize> = (0..lies.len()).collect();
        order.par_sort_unstable_by(|&a, &b| {
            (lies[a].thin.cmp(&lies[b].thin))
                .then(lies[b].area.total_cmp(&lies[a].area))
                .then(a.cmp(&b))
        });
        let mut face_of = vec![NONE; lies.len()];
        let mut planes: Vec<Plane> = Vec::new();
        let mut open = Vec::new();
        for seed in order {
            if face_of[seed] != NONE {
                continue;
            }
            check(stop)?;
            let face = planes.len() as u32;
            let (origin, up) = (self.corners(seed)[0], lies[seed].normal);
            planes.push(Plane {
                origin,
                normal: up,
                // The thin ones come last, so all of its triangles are.
                thin: lies[seed].thin,
            });
            face_of[seed] = face;
            open.push(seed);
            while let Some(t) = open.pop() {
                for other in &self.twin[t * 3..t * 3 + 3] {
                    let o = *other as usize / 3;
                    if *other != NONE
                        && face_of[o] == NONE
                        && (lies[o].sliver || dot(lies[o].normal, up) >= lies[o].near)
                        && (self.corners(o).iter())
                            .all(|p| dot(sub(*p, origin), up).abs() <= tolerance)
                    {
                        face_of[o] = face;
                        open.push(o);
                    }
                }
            }
        }
        Ok((face_of, planes))
    }

    /// The triangles that hang together.
    fn pieces(&self) -> Vec<Vec<usize>> {
        let mut seen = vec![false; self.triangles.len()];
        let mut pieces = Vec::new();
        for seed in 0..self.triangles.len() {
            if std::mem::replace(&mut seen[seed], true) {
                continue;
            }
            let (mut open, mut all) = (vec![seed], Vec::new());
            while let Some(t) = open.pop() {
                all.push(t);
                for other in &self.twin[t * 3..t * 3 + 3] {
                    let o = *other as usize / 3;
                    if *other != NONE && !std::mem::replace(&mut seen[o], true) {
                        open.push(o);
                    }
                }
            }
            all.sort_unstable();
            pieces.push(all);
        }
        pieces
    }
}

pub(super) fn check(stop: &AtomicBool) -> Result<(), WriteError> {
    if stop.load(Ordering::Relaxed) {
        Err(WriteError::Stopped)
    } else {
        Ok(())
    }
}

/// A closed piece that faces outward, and what is hollow in it.
struct Body {
    pieces: Vec<usize>,
    bounds: [P3; 2],
    volume: f64,
    turned: bool,
}

/// The triangles as flat faces; none when no triangle has a size.
pub fn flatten(
    points: &[P3],
    triangles: &[[u32; 3]],
    stop: &AtomicBool,
) -> Result<Option<Flattened>, WriteError> {
    let (points, triangles, tolerance) = weld(points, triangles);
    if triangles.is_empty() {
        return Ok(None);
    }
    let mut found = Flattened {
        tolerance,
        ..Flattened::default()
    };
    let mut surface = Surface {
        points,
        triangles,
        twin: Vec::new(),
    };
    surface.join(&mut found);
    let (face_of, planes) = surface.faces(tolerance, stop)?;
    let pieces = surface.pieces();

    let mut bodies: Vec<Body> = Vec::new();
    let mut hollows = Vec::new();
    let mut sheets = Vec::new();
    for (i, piece) in pieces.iter().enumerate() {
        let closed = (piece.iter()).all(|&t| !surface.twin[t * 3..t * 3 + 3].contains(&NONE));
        let volume = surface.volume(piece);
        let body = Body {
            pieces: vec![i],
            bounds: surface.bounds(piece),
            volume,
            turned: false,
        };
        if !closed || volume == 0.0 {
            sheets.push(i);
        } else if volume > 0.0 {
            bodies.push(body);
        } else {
            hollows.push(body);
        }
    }
    // The bodies hollows were looked for in, ready to be asked.
    let mut trees: FxHashMap<usize, raycast::Tree> = FxHashMap::default();
    let outward = bodies.len();
    for mut hollow in hollows {
        check(stop)?;
        let largest = (pieces[hollow.pieces[0]].iter())
            .max_by(|&&a, &&b| {
                length(surface.across(a))
                    .total_cmp(&length(surface.across(b)))
                    .then(b.cmp(&a))
            })
            .map(|&t| surface.corners(t));
        let [a, b, c] = largest.unwrap_or_default();
        let probe = times(plus(plus(a, b, 1.0), c, 1.0), 1.0 / 3.0);
        let mut around: Vec<usize> = (0..outward)
            .filter(|&i| {
                let ([low, high], [from, to]) = (bodies[i].bounds, hollow.bounds);
                (0..3).all(|k| low[k] <= from[k] && high[k] >= to[k])
            })
            .collect();
        around.sort_by(|&a, &b| bodies[a].volume.total_cmp(&bodies[b].volume));
        let inside = around.into_iter().find(|&i| {
            let tree = trees.entry(i).or_insert_with(|| {
                let own = pieces[bodies[i].pieces[0]].iter();
                raycast::Tree::new(&Mesh::from_triangle_soup(
                    own.map(|&t| surface.corners(t).map(|p| p.map(|v| v as f32))),
                ))
            });
            tree.winding(probe, 2) != 0
        });
        match inside {
            Some(i) => bodies[i].pieces.push(hollow.pieces[0]),
            None => {
                found.turned += 1;
                hollow.turned = true;
                bodies.push(hollow);
            }
        }
    }

    let mut lay = Lay {
        surface: &surface,
        face_of: &face_of,
        planes: &planes,
        tolerance,
        leaving: vec![0; surface.points.len()],
        place: vec![NONE; surface.points.len()],
        chains: FxHashMap::default(),
        done: vec![false; surface.twin.len()],
    };
    for body in &bodies {
        check(stop)?;
        let mut piece = Piece::default();
        for &i in &body.pieces {
            let shell = lay.shell(&mut piece, &pieces[i], body.turned);
            piece.shells.push(shell);
        }
        found.pieces.push(piece);
    }
    for i in sheets {
        check(stop)?;
        let mut piece = Piece {
            open: true,
            ..Piece::default()
        };
        let shell = lay.shell(&mut piece, &pieces[i], false);
        piece.shells.push(shell);
        found.pieces.push(piece);
    }
    Ok(Some(found))
}

/// Makes faces with shared edges of the triangles.
struct Lay<'a> {
    surface: &'a Surface,
    face_of: &'a [u32],
    planes: &'a [Plane],
    tolerance: f64,
    /// How many edges between faces end at each point, in the piece at hand.
    leaving: Vec<u32>,
    /// Which of the piece's points each became.
    place: Vec<u32>,
    /// The edges a run of sides became, by its first side.
    chains: FxHashMap<u32, std::ops::Range<u32>>,
    done: Vec<bool>,
}

impl Lay<'_> {
    /// The face across a side.
    fn across(&self, side: u32) -> u32 {
        match self.surface.twin[side as usize] {
            NONE => NONE,
            other => self.face_of[other as usize / 3],
        }
    }

    fn shell(&mut self, piece: &mut Piece, triangles: &[usize], turned: bool) -> Vec<Flat> {
        let surface = self.surface;
        let mut borders: Vec<(u32, u32)> = (triangles.iter())
            .flat_map(|&t| {
                let face = self.face_of[t];
                (t as u32 * 3..t as u32 * 3 + 3).map(move |side| (face, side))
            })
            .filter(|&(face, side)| self.across(side) != face)
            .collect();
        borders.sort_unstable();
        for &(_, side) in &borders {
            self.leaving[surface.from(side) as usize] += 1;
            if surface.twin[side as usize] == NONE {
                self.leaving[surface.to(side) as usize] += 1;
            }
        }
        let mut shell = Vec::new();
        for of_face in self.neighbours_in_turn(&borders) {
            let face = of_face[0].0;
            let Plane { origin, normal, .. } = self.planes[face as usize];
            let mut rings = Vec::new();
            for &(_, start) in of_face {
                if !self.done[start as usize] {
                    rings.push(self.ring(piece, face, start));
                }
            }
            // The outer border runs round the most, leftward.
            if rings.len() > 1 {
                let round = |ring: &[(u32, bool)]| {
                    let from = |&(edge, with): &(u32, bool)| {
                        let at = piece.edges[edge as usize][usize::from(!with)];
                        sub(piece.points[at as usize], origin)
                    };
                    (0..ring.len())
                        .map(|k| cross(from(&ring[k]), from(&ring[(k + 1) % ring.len()])))
                        .map(|area| dot(area, normal))
                        .sum::<f64>()
                };
                let areas: Vec<f64> = rings.iter().map(|ring| round(ring)).collect();
                let outer = (0..rings.len()).max_by(|&a, &b| areas[a].total_cmp(&areas[b]));
                rings.swap(0, outer.unwrap_or(0));
            }
            let normal = if turned { times(normal, -1.0) } else { normal };
            if turned {
                for ring in &mut rings {
                    ring.reverse();
                    for (_, with) in ring {
                        *with = !*with;
                    }
                }
            }
            shell.push(Flat {
                origin,
                normal,
                borders: rings,
            });
        }
        for &(_, side) in &borders {
            for point in [surface.from(side), surface.to(side)] {
                self.leaving[point as usize] = 0;
                self.place[point as usize] = NONE;
            }
        }
        self.chains.clear();
        shell
    }

    /// The sides of each face of a shell, every face after one it shares an
    /// edge with. Open CASCADE puts a shell together face by face
    /// (`ShapeFix_Shell`, `GetShells`) and goes over all that are left again
    /// for one that does not join on yet: a large shell in another order is
    /// slow for it to read (docs/COMPARING.md "Writing STEP files").
    fn neighbours_in_turn<'s>(&self, borders: &'s [(u32, u32)]) -> Vec<&'s [(u32, u32)]> {
        let faces: Vec<&[(u32, u32)]> = borders.chunk_by(|a, b| a.0 == b.0).collect();
        let mut waiting = vec![true; faces.len()];
        let mut order = Vec::with_capacity(faces.len());
        for first in 0..faces.len() {
            if std::mem::take(&mut waiting[first]) {
                order.push(faces[first]);
            }
            let mut at = order.len().saturating_sub(1);
            while let Some(of_face) = order.get(at).copied() {
                for &(_, side) in of_face {
                    let other = faces.binary_search_by_key(&self.across(side), |f| f[0].0);
                    if let Ok(k) = other
                        && std::mem::take(&mut waiting[k])
                    {
                        order.push(faces[k]);
                    }
                }
                at += 1;
            }
        }
        order
    }

    /// One border of a face as edges, from a side of it.
    fn ring(&mut self, piece: &mut Piece, face: u32, start: u32) -> Vec<(u32, bool)> {
        let surface = self.surface;
        let mut round = Vec::new();
        let mut side = start;
        while !std::mem::replace(&mut self.done[side as usize], true) {
            round.push(side);
            // Turn about the end through the face's own triangles.
            side = next(side);
            while self.across(side) == face {
                side = next(surface.twin[side as usize]);
            }
        }
        let n = round.len();
        // Two faces are on either side of a run; it ends where a third comes.
        let corner = |i: usize| {
            self.leaving[surface.from(round[i]) as usize] != 2
                || self.across(round[(i + n - 1) % n]) != self.across(round[i])
        };
        let corners: Vec<usize> = (0..n).filter(|&i| corner(i)).collect();
        // All of it between two faces: both have to begin at one point.
        let corners = if corners.is_empty() {
            let low = (0..n).min_by_key(|&i| surface.from(round[i]));
            vec![low.unwrap_or(0)]
        } else {
            corners
        };
        let mut uses = Vec::with_capacity(corners.len());
        for (k, &from) in corners.iter().enumerate() {
            let until = corners.get(k + 1).copied().unwrap_or(corners[0] + n);
            let run: Vec<u32> = (from..until).map(|i| round[i % n]).collect();
            let last = run[run.len() - 1];
            if let Some(edges) = self.chains.get(&surface.twin[last as usize]) {
                uses.extend(edges.clone().rev().map(|edge| (edge, false)));
                continue;
            }
            let mut points: Vec<u32> = run.iter().map(|&s| surface.from(s)).collect();
            points.push(surface.to(last));
            let begin = piece.edges.len() as u32;
            // A thin face would have nothing left between its borders.
            let thin = |face: u32| face != NONE && self.planes[face as usize].thin;
            let kept = if thin(face) || thin(self.across(last)) {
                points
            } else {
                self.straighten(&points)
            };
            for pair in kept.windows(2) {
                let ends = [pair[0], pair[1]].map(|v| {
                    let place = &mut self.place[v as usize];
                    if *place == NONE {
                        *place = piece.points.len() as u32;
                        piece.points.push(surface.at(v));
                    }
                    *place
                });
                piece.edges.push(ends);
            }
            let edges = begin..piece.edges.len() as u32;
            self.chains.insert(run[0], edges.clone());
            uses.extend(edges.map(|edge| (edge, true)));
        }
        uses
    }

    /// The points of a run without those that lie on the line between the
    /// ones kept.
    fn straighten(&self, points: &[u32]) -> Vec<u32> {
        let mut kept = vec![points[0]];
        let mut open = vec![(0, points.len() - 1)];
        while let Some((from, to)) = open.pop() {
            let (a, b) = (self.surface.at(points[from]), self.surface.at(points[to]));
            let way = sub(b, a);
            let long = dot(way, way);
            let (mut off, mut at) = (0.0, from);
            for (i, &point) in points.iter().enumerate().take(to).skip(from + 1) {
                let p = self.surface.at(point);
                let t = if long > 0.0 {
                    (dot(sub(p, a), way) / long).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let away = distance(p, plus(a, way, t));
                if away > off {
                    (off, at) = (away, i);
                }
            }
            if at > from && (off > self.tolerance || points[from] == points[to]) {
                open.push((at, to));
                open.push((from, at));
            } else {
                kept.push(points[to]);
            }
        }
        kept
    }
}

/// Two directions across another, the second turned left from the first as
/// seen against it.
pub fn along(normal: P3) -> [P3; 2] {
    let lean = if normal[0].abs() < 0.8 {
        [1.0, 0.0, 0.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    let y = unit(cross(normal, lean)).unwrap_or(lean);
    [cross(y, normal), y]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(mesh: &Mesh) -> Flattened {
        let points: Vec<P3> = (mesh.vertices.iter()).map(|p| p.map(f64::from)).collect();
        let made = flatten(&points, &mesh.triangles, &AtomicBool::new(false));
        made.unwrap().unwrap()
    }

    /// Open CASCADE reads a large shell in a time that grows with its
    /// square unless each face joins on to those before it.
    #[test]
    fn every_face_of_a_shell_joins_on_to_one_before_it() {
        let mesh = edge_mesh::primitives::torus(20.0, 5.0);
        let found = flat(&mesh);
        let [piece] = &found.pieces[..] else {
            panic!("{} pieces", found.pieces.len());
        };
        assert!(piece.shells[0].len() > 500);
        let mut known = vec![false; piece.edges.len()];
        for (k, face) in piece.shells[0].iter().enumerate() {
            let edges = || {
                face.borders
                    .iter()
                    .flatten()
                    .map(|(edge, _)| *edge as usize)
            };
            assert!(k == 0 || edges().any(|edge| known[edge]), "face {k}");
            for edge in edges() {
                known[edge] = true;
            }
        }
    }

    /// Every edge is run along once each way, and no corner is off its
    /// face's plane by more than what counts as one point.
    #[test]
    fn faces_share_their_edges_and_are_flat() {
        for mesh in [
            edge_mesh::primitives::sphere(7.0),
            edge_mesh::primitives::torus(300.0, 5.0),
            edge_mesh::primitives::cylinder(4.0, 9.0),
        ] {
            let found = flat(&mesh);
            let piece = &found.pieces[0];
            let mut ways = vec![[0; 2]; piece.edges.len()];
            for face in &piece.shells[0] {
                for &(edge, with) in face.borders.iter().flatten() {
                    ways[edge as usize][usize::from(with)] += 1;
                    for end in piece.edges[edge as usize] {
                        let off = sub(piece.points[end as usize], face.origin);
                        assert!(dot(off, face.normal).abs() <= found.tolerance);
                    }
                }
            }
            assert!(ways.iter().all(|way| *way == [1, 1]));
        }
    }
}
