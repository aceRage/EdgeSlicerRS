//! A shape as one mesh: its edges are cut, then its faces between them, and
//! what comes out is checked for gaps and turned the right way out.

use std::sync::atomic::{AtomicBool, Ordering};

use rayon::prelude::*;
use rustc_hash::FxHashMap;

use crate::face::{FaceMesh, mesh, volume};
use crate::math::{P3, distance};
use crate::outline::{Lines, OWN};
use crate::shape::{Edge, Face, Kind, Loop, Shape};
use crate::{Fineness, StepError};

/// Vertices closer than this are one where a solid does not close, in mm.
const TOGETHER: f64 = 1e-3;

pub struct Solid {
    shape: Shape,
}

pub struct Cut {
    pub points: Vec<P3>,
    pub triangles: Vec<[u32; 3]>,
    pub notes: Vec<String>,
    /// Whether faces had to be turned round: the file has them wrong.
    pub turned: bool,
    /// How many of the triangles each face has, in their order; none for
    /// ready ones.
    pub of_faces: Vec<usize>,
}

impl Solid {
    pub fn new(mut shape: Shape) -> Self {
        sew(&mut shape);
        Self { shape }
    }

    pub fn kind(&self) -> Kind {
        self.shape.kind
    }

    pub fn shape(&self) -> &Shape {
        &self.shape
    }

    pub fn cut(&self, fine: Fineness, stop: &AtomicBool) -> Result<Cut, StepError> {
        let shape = &self.shape;
        if let Some(ready) = &shape.ready {
            let mut cut = Cut {
                points: ready.points.clone(),
                triangles: ready.triangles.clone(),
                notes: vec![],
                turned: false,
                of_faces: vec![],
            };
            if shape.kind == Kind::Solid {
                cut.turned = outside_out(&cut.points, &mut cut.triangles, false);
            }
            return Ok(cut);
        }
        let faces: Vec<&Face> = shape.shells.iter().flat_map(|shell| &shell.faces).collect();
        // Where the straight pieces of two edges of a face cross, though the
        // edges do not, these are cut finer, for all of their faces.
        let mut steps = vec![0u32; shape.edges.len()];
        let mut lines = lines(shape, &steps, fine)?;
        let mut meshes: Vec<FaceMesh> = Vec::new();
        let mut crossed: Vec<usize> = Vec::new();
        for round in 0..4 {
            meshes = (faces.par_iter())
                .map(|face| {
                    if stop.load(Ordering::Relaxed) {
                        return Err(StepError::Stopped);
                    }
                    mesh(shape, face, &lines, fine, stop).map_err(|what| StepError::Entity {
                        id: face.id,
                        name: "ADVANCED_FACE".into(),
                        what,
                    })
                })
                .collect::<Result<Vec<_>, _>>()?;
            if stop.load(Ordering::Relaxed) {
                return Err(StepError::Stopped);
            }
            crossed = (0..faces.len()).filter(|&at| meshes[at].crossed).collect();
            if crossed.is_empty() || round == 3 {
                break;
            }
            let mut finer = vec![false; shape.edges.len()];
            for &at in &crossed {
                for edge in edges_of(faces[at]) {
                    finer[edge] |= !straight(&shape.edges[edge]);
                }
            }
            if !finer.contains(&true) {
                break;
            }
            for (step, &finer) in steps.iter_mut().zip(&finer) {
                *step += u32::from(finer);
            }
            lines = self::lines(shape, &steps, fine)?;
        }
        let mut notes = Vec::new();
        for &at in &crossed {
            notes.push(format!(
                "the outline of face #{} crosses itself",
                faces[at].id
            ));
        }
        let mut cut = Cut {
            points: lines.points,
            triangles: vec![],
            notes,
            turned: false,
            of_faces: vec![],
        };
        let mut parts = Vec::with_capacity(faces.len());
        for mesh in meshes {
            let start = cut.points.len() as u32;
            cut.points.extend(mesh.own);
            if cut.points.len() >= OWN as usize {
                return Err(StepError::TooFine);
            }
            parts.push(
                (mesh.triangles.into_iter())
                    .map(|triangle| {
                        triangle.map(|id| if id >= OWN { id - OWN + start } else { id })
                    })
                    .collect::<Vec<_>>(),
            );
        }
        cut.of_faces = parts.iter().map(Vec::len).collect();
        if shape.kind == Kind::Solid {
            let mut first = 0;
            for shell in &shape.shells {
                let own = &mut parts[first..first + shell.faces.len()];
                first += shell.faces.len();
                cut.turned |= agree(own);
                let gaps = gaps(own);
                if gaps > 0 {
                    cut.notes.push(format!(
                        "solid #{} is not closed: {gaps} sides of triangles have no neighbour",
                        shape.id
                    ));
                }
                let mut triangles: Vec<[u32; 3]> = own.concat();
                cut.turned |= outside_out(&cut.points, &mut triangles, shell.hollow);
                cut.triangles.extend(triangles);
            }
        } else {
            cut.triangles = parts.concat();
        }
        Ok(cut)
    }
}

pub fn edges_of(face: &Face) -> impl Iterator<Item = usize> {
    face.loops
        .iter()
        .flat_map(|bound| match bound {
            Loop::Edges(uses) => uses.as_slice(),
            Loop::Point => &[],
        })
        .map(|used| used.edge)
}

fn straight(edge: &Edge) -> bool {
    (edge.curve.as_ref()).is_none_or(|curve| matches!(**curve, crate::curve::Curve::Line { .. }))
}

/// The points along every edge, the vertices first.
fn lines(shape: &Shape, steps: &[u32], fine: Fineness) -> Result<Lines, StepError> {
    let cuts = (shape.edges.par_iter().zip(steps))
        .map(|(edge, &step)| {
            let Some(curve) = &edge.curve else {
                return Ok(vec![]);
            };
            let [a, b] = edge.span;
            let mut cuts = curve.cut(a, b, fine.of_edges(step))?;
            // One that closes on itself is a loop, whatever its size.
            if edge.ends[0] == edge.ends[1] && cuts.len() < 4 {
                cuts = (0..=3).map(|k| a + (b - a) * f64::from(k) / 3.0).collect();
            }
            Ok((cuts[1..cuts.len() - 1].iter())
                .map(|&t| curve.at(t).0)
                .collect::<Vec<P3>>())
        })
        .collect::<Result<Vec<_>, StepError>>()?;
    let mut points = shape.points.clone();
    let mut along = Vec::with_capacity(cuts.len());
    for (edge, inner) in shape.edges.iter().zip(cuts) {
        let start = points.len() as u32;
        let mut ids = vec![edge.ends[0] as u32];
        ids.extend(start..start + inner.len() as u32);
        ids.push(edge.ends[1] as u32);
        points.extend(inner);
        if points.len() >= OWN as usize {
            return Err(StepError::TooFine);
        }
        along.push(ids);
    }
    Ok(Lines { points, along })
}

/// The sides of triangles, each by its lower end first, with how often it is
/// run up and how often down.
fn sides(parts: &[Vec<[u32; 3]>]) -> FxHashMap<[u32; 2], [u32; 2]> {
    let mut sides: FxHashMap<[u32; 2], [u32; 2]> = FxHashMap::default();
    for &[a, b, c] in parts.iter().flatten() {
        for [from, to] in [[a, b], [b, c], [c, a]] {
            let held = sides.entry([from.min(to), from.max(to)]).or_default();
            held[usize::from(from > to)] += 1;
        }
    }
    sides
}

/// How many sides lack one that runs against them.
fn gaps(parts: &[Vec<[u32; 3]>]) -> usize {
    sides(parts)
        .values()
        .map(|[up, down]| up.abs_diff(*down) as usize)
        .sum()
}

/// Turns faces around that lie the other way than their neighbours, which
/// some writers' files have. The largest one is taken to be right; if it is
/// not, the volume will say so. Answers whether there was one.
fn agree(parts: &mut [Vec<[u32; 3]>]) -> bool {
    let clashes = |held: &[u32; 2]| held[0] != held[1] && held[0] + held[1] == 2;
    if !sides(parts).values().any(clashes) {
        return false;
    }
    let mut by_side: FxHashMap<[u32; 2], Vec<(usize, bool)>> = FxHashMap::default();
    for (part, triangles) in parts.iter().enumerate() {
        for &[a, b, c] in triangles {
            for [from, to] in [[a, b], [b, c], [c, a]] {
                by_side
                    .entry([from.min(to), from.max(to)])
                    .or_default()
                    .push((part, from < to));
            }
        }
    }
    let mut near: Vec<Vec<(usize, bool)>> = vec![Vec::new(); parts.len()];
    for held in by_side.values() {
        if let [(a, up_a), (b, up_b)] = held[..]
            && a != b
        {
            near[a].push((b, up_a != up_b));
            near[b].push((a, up_a != up_b));
        }
    }
    for held in &mut near {
        held.sort_unstable();
        held.dedup();
    }
    let mut order: Vec<usize> = (0..parts.len()).collect();
    order.sort_by_key(|&part| std::cmp::Reverse(parts[part].len()));
    let mut turned: Vec<Option<bool>> = vec![None; parts.len()];
    for start in order {
        if turned[start].is_some() {
            continue;
        }
        turned[start] = Some(false);
        let mut waiting = vec![start];
        while let Some(part) = waiting.pop() {
            let own = turned[part] == Some(true);
            for &(other, fits) in &near[part] {
                if turned[other].is_none() {
                    turned[other] = Some(own != !fits);
                    waiting.push(other);
                }
            }
        }
    }
    for (part, turned) in parts.iter_mut().zip(turned) {
        if turned == Some(true) {
            for triangle in part {
                triangle.swap(1, 2);
            }
        }
    }
    true
}

/// A shell holds what is inside it, a hollow one what is outside. Answers
/// whether it had to be turned for that.
fn outside_out(points: &[P3], triangles: &mut [[u32; 3]], hollow: bool) -> bool {
    let total: f64 = triangles
        .iter()
        .map(|triangle| {
            let [a, b, c] = triangle.map(|k| points[k as usize]);
            volume(a, b, c)
        })
        .sum();
    let wrong = (total < 0.0) != hollow && total != 0.0;
    if wrong {
        for triangle in triangles {
            triangle.swap(1, 2);
        }
    }
    wrong
}

/// Makes one edge of two that lie on each other where the file gives every
/// face its own, as some writers do.
fn sew(shape: &mut Shape) {
    let mut uses = vec![0u32; shape.edges.len()];
    for face in shape.shells.iter().flat_map(|shell| &shell.faces) {
        for edge in edges_of(face) {
            uses[edge] += 1;
        }
    }
    if shape.kind != Kind::Solid || !uses.contains(&1) {
        return;
    }
    // Vertices first, by cells as wide as what may be between two.
    let cell = |point: P3| point.map(|c| (c / TOGETHER).floor() as i64);
    let mut cells: FxHashMap<[i64; 3], Vec<usize>> = FxHashMap::default();
    let mut same: Vec<usize> = (0..shape.points.len()).collect();
    for (at, &point) in shape.points.iter().enumerate() {
        let own = cell(point);
        let mut found = None;
        for k in 0..27 {
            let near = [
                own[0] + k % 3 - 1,
                own[1] + k / 3 % 3 - 1,
                own[2] + k / 9 - 1,
            ];
            for &other in cells.get(&near).into_iter().flatten() {
                let far = distance(shape.points[other], point);
                if far < TOGETHER && found.is_none_or(|(best, _)| far < best) {
                    found = Some((far, other));
                }
            }
        }
        match found {
            Some((_, other)) => same[at] = other,
            None => cells.entry(own).or_default().push(at),
        }
    }
    for edge in &mut shape.edges {
        // An edge shorter than that stays one.
        let ends = edge.ends.map(|end| same[end]);
        if (ends[0] == ends[1]) == (edge.ends[0] == edge.ends[1]) {
            edge.ends = ends;
        }
    }
    let middle = |edge: &Edge| match &edge.curve {
        Some(curve) => curve.at(0.5 * (edge.span[0] + edge.span[1])).0,
        None => {
            let [a, b] = edge.ends.map(|end| shape.points[end]);
            [0, 1, 2].map(|c| 0.5 * (a[c] + b[c]))
        }
    };
    let mut by_ends: FxHashMap<[usize; 2], Vec<usize>> = FxHashMap::default();
    // Which edge stands for each, and whether it runs the same way.
    let mut stands: Vec<(usize, bool)> = (0..shape.edges.len()).map(|at| (at, true)).collect();
    for at in 0..shape.edges.len() {
        if uses[at] != 1 {
            continue;
        }
        let edge = &shape.edges[at];
        let [a, b] = edge.ends;
        let held = by_ends.entry([a.min(b), a.max(b)]).or_default();
        let point = middle(edge);
        let other = held.iter().copied().find(|&other| {
            let other = &shape.edges[other];
            match &other.curve {
                Some(curve) => curve.locate(point).1 < 10.0 * TOGETHER,
                None => distance(middle(other), point) < 10.0 * TOGETHER,
            }
        });
        let Some(other) = other else {
            held.push(at);
            continue;
        };
        let forward = if a != b {
            shape.edges[other].ends == [a, b]
        } else {
            // Both go around: a point a quarter on tells which way.
            let quarter = |edge: &Edge, part: f64| {
                let [from, to] = edge.span;
                (edge.curve.as_ref()).map(|curve| curve.at(from + (to - from) * part).0)
            };
            let own = quarter(edge, 0.25).unwrap_or(point);
            let off = |part: f64| {
                quarter(&shape.edges[other], part).map_or(0.0, |there| distance(there, own))
            };
            off(0.25) <= off(0.75)
        };
        stands[at] = (other, forward);
    }
    for face in shape.shells.iter_mut().flat_map(|shell| &mut shell.faces) {
        for bound in &mut face.loops {
            if let Loop::Edges(uses) = bound {
                for used in uses {
                    let (other, forward) = stands[used.edge];
                    used.edge = other;
                    used.forward = used.forward == forward;
                }
            }
        }
    }
}
