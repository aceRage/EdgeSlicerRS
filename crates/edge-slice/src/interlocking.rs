//! Beams that key two materials into each other where they touch
//! (`interlocking_beam`), ported from the reference's
//! Feature/Interlocking/InterlockingGenerator.cpp and VoxelUtils.cpp, which
//! are CuraEngine's.
//!
//! The space both materials share is laid out in cells two beams wide and
//! two beams high. A cell near the face between them, and not near the
//! outside, is given over to beams: one beam of each material side by side,
//! running one way in the lower half of the cell and across in the upper
//! half, so that each holds the other from above and below.
//!
//! Not as the reference:
//! - It turns what lies near the beams the wrong way about (by the beams'
//!   angle once more, not back) before looking for thin strips there, so
//!   with beams at an angle it looks in the wrong place
//!   (`handleThinAreas`). Here it is turned back.
//! - The gap across which two parts count as touching is meant as 0.1 mm
//!   and is given in CuraEngine's microns, a ten-thousandth of a
//!   millimetre as the reference counts. Here it is 0.1 mm.
//! - It closes the cracks of both materials on every layer once strips are
//!   looked for, on layers with no beam too. Here only where a strip was
//!   made wider, which is what it is for.
//! - Cells inside a face are told by their middles. The reference draws
//!   lines a cell apart or up to a fifth more over the face, so that some
//!   cells inside it get none.

use std::collections::BTreeSet;

use edge_clip::{ClipError, Join};
use edge_geom::{Coord, ExPolygon, Point2, Polygon};
use rayon::prelude::*;

/// How wide a gap may be between two parts that count as touching.
const TOUCHING: Coord = 100_000;
/// `rounding_errors` of the reference's `handleThinAreas`.
const ROUNDING: Coord = 5;

/// What the beams are to be like (`interlocking_beam_width`,
/// `interlocking_beam_layer_count`, `interlocking_depth`,
/// `interlocking_boundary_avoidance`, `interlocking_orientation`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Beams {
    /// How wide a beam is; a cell is two.
    pub width: Coord,
    /// How many layers high a beam is; a cell is two beams.
    pub layers: usize,
    /// How many cells from the face between the materials beams reach.
    pub depth: usize,
    /// How many cells from the outside there are none.
    pub avoidance: usize,
    /// Which way they run, in degrees.
    pub angle: f64,
}

/// One of the two materials.
pub struct Side<'a> {
    /// Its share of each layer.
    pub layers: &'a mut [Vec<ExPolygon>],
    /// How wide its outer wall is on a layer 0.1 mm high, which thin strips
    /// are grown and cracks closed by.
    pub wall: Coord,
}

type Cells = BTreeSet<(i64, i64)>;

/// Keys `a` and `b` into each other: coordinates are from the middle of the
/// object both are of, the beams' pattern being laid out from there. Says
/// which layers were changed.
pub fn interlock(a: Side<'_>, b: Side<'_>, beams: &Beams) -> Result<Vec<bool>, ClipError> {
    let count = a.layers.len().min(b.layers.len());
    let mut changed = vec![false; count];
    if beams.width <= 0 || beams.layers == 0 || beams.depth == 0 {
        return Ok(changed);
    }
    let turn = Turn::by(beams.angle);
    let grid = Grid {
        width: 2 * beams.width,
        height: 2 * beams.layers as i64,
    };
    // The cells near both materials' surfaces.
    let near = Kernel::prism(beams.depth);
    let shell = |layers: &[Vec<ExPolygon>]| {
        let turned: Vec<Vec<ExPolygon>> = layers.par_iter().map(|own| turn.all(own)).collect();
        grid.boundary(&turned, &near)
    };
    let (of_a, of_b) = (shell(a.layers)?, shell(b.layers)?);
    let mut cells: Vec<Cells> = (of_a.iter().zip(&of_b))
        .map(|(a, b)| a.intersection(b).copied().collect())
        .collect();
    if cells.iter().all(Cells::is_empty) {
        return Ok(changed);
    }
    // Both together, small gaps between them closed.
    let whole = (0..count)
        .into_par_iter()
        .map(|layer| {
            let both = [a.layers[layer].as_slice(), b.layers[layer].as_slice()].concat();
            edge_clip::closing(&both, TOUCHING / 2, Join::MITER)
        })
        .collect::<Result<Vec<_>, _>>()?;
    if beams.avoidance > 0 {
        let mut turned: Vec<Vec<ExPolygon>> = whole.par_iter().map(|own| turn.all(own)).collect();
        // Air above the last layer, for its top.
        turned.push(Vec::new());
        let air = grid.boundary(&turned, &Kernel::prism(beams.avoidance))?;
        for (cells, air) in cells.iter_mut().zip(&air) {
            cells.retain(|cell| !air.contains(cell));
        }
        let widened = widen_strips(
            &mut *a.layers,
            &mut *b.layers,
            a.wall.min(b.wall),
            &cells,
            grid,
            beams,
            &turn,
        )?;
        for (changed, widened) in changed.iter_mut().zip(widened) {
            *changed |= widened;
        }
    }
    // The beams of each material, the layers of one beam alike.
    let structure: Vec<[Vec<ExPolygon>; 2]> = (0..count.div_ceil(beams.layers))
        .into_par_iter()
        .map(|beam| {
            let empty = Cells::new();
            let cells = cells.get(beam / 2).unwrap_or(&empty);
            [0, 1].map(|side| turn.back(&grid.beams(cells, side, beam % 2 == 1)))
        })
        .collect();
    let laid = (a.layers[..count].par_iter_mut())
        .zip(&mut b.layers[..count])
        .zip(&whole)
        .enumerate()
        .map(|(layer, ((a, b), whole))| {
            let [of_a, of_b] = &structure[layer / beams.layers];
            if of_a.is_empty() || whole.is_empty() {
                return Ok(false);
            }
            for (own, its, others) in [(a, of_a, of_b), (b, of_b, of_a)] {
                let mut left = edge_clip::difference(own, others)?;
                left.extend(edge_clip::intersection(its, whole)?);
                *own = edge_clip::union_ex(&left)?;
            }
            Ok(true)
        })
        .collect::<Result<Vec<bool>, ClipError>>()?;
    for (changed, laid) in changed.iter_mut().zip(laid) {
        *changed |= laid;
    }
    Ok(changed)
}

/// A turn about the origin, and back.
struct Turn {
    cos: f64,
    sin: f64,
}

impl Turn {
    /// In single precision, as the reference keeps the angle.
    fn by(degrees: f64) -> Self {
        let (sin, cos) = f64::from(degrees.to_radians() as f32).sin_cos();
        Self { cos, sin }
    }

    fn turned(regions: &[ExPolygon], cos: f64, sin: f64) -> Vec<ExPolygon> {
        let ring = |ring: &Polygon| Polygon {
            points: (ring.points.iter())
                .map(|point| {
                    let (x, y) = (point.x as f64, point.y as f64);
                    Point2 {
                        x: (cos * x - sin * y).round() as Coord,
                        y: (cos * y + sin * x).round() as Coord,
                    }
                })
                .collect(),
        };
        (regions.iter())
            .map(|region| ExPolygon {
                contour: ring(&region.contour),
                holes: region.holes.iter().map(ring).collect(),
            })
            .collect()
    }

    fn all(&self, regions: &[ExPolygon]) -> Vec<ExPolygon> {
        Self::turned(regions, self.cos, self.sin)
    }

    fn back(&self, regions: &[ExPolygon]) -> Vec<ExPolygon> {
        Self::turned(regions, self.cos, -self.sin)
    }
}

/// The cells about one that count as near it: within a diamond across, and
/// straight up and down (`DilationKernel`, `PRISM`).
struct Kernel {
    size: i64,
    across: Vec<(i64, i64)>,
}

impl Kernel {
    fn prism(size: usize) -> Self {
        let size = size as i64;
        let (start, end) = (-(size / 2), size - size / 2);
        let mult = size * size * size;
        let far = |at: i64| {
            let limit = if at < 0 { start } else { end - 1 };
            mult * at / if limit == 0 { 1 } else { limit }
        };
        let across = (start..end)
            .flat_map(|x| (start..end).map(move |y| (x, y)))
            .filter(|&(x, y)| far(x) + far(y) <= mult)
            .collect();
        Self { size, across }
    }

    fn up(&self) -> std::ops::Range<i64> {
        -(self.size / 2)..self.size - self.size / 2
    }

    fn even(&self) -> bool {
        self.size % 2 == 0
    }
}

/// The cells: how wide, and how many layers high.
#[derive(Clone, Copy)]
struct Grid {
    width: Coord,
    height: i64,
}

impl Grid {
    /// `toGridCoord`: what lies on the edge between two cells below zero
    /// goes to the lower one.
    fn cell(at: i64, size: i64) -> i64 {
        at / size - i64::from(at < 0)
    }

    /// The cells near the surface of what `layers` hold, by their height:
    /// those its outlines run through on each layer, those inside what
    /// a layer has and the one below has not or the other way round, and
    /// what `kernel` counts as near them (`addBoundaryCells`).
    fn boundary(
        &self,
        layers: &[Vec<ExPolygon>],
        kernel: &Kernel,
    ) -> Result<Vec<Cells>, ClipError> {
        // The middle of an even kernel is a cell's corner.
        let (across, up) = if kernel.even() {
            (self.width / 2, self.height / 2)
        } else {
            (0, 0)
        };
        let met = (0..layers.len())
            .into_par_iter()
            .map(|layer| {
                let own = &layers[layer];
                let (mut walls, mut faces) = (Cells::new(), Cells::new());
                for ring in own.iter().flat_map(ExPolygon::rings) {
                    let Some(last) = ring.points.last() else {
                        continue;
                    };
                    let moved = |p: &Point2| [p.x + across, p.y + across];
                    let mut from = moved(last);
                    for point in &ring.points {
                        let to = moved(point);
                        self.along(from, to, &mut walls);
                        from = to;
                    }
                }
                let skin = match layer.checked_sub(1).map(|below| &layers[below]) {
                    None => own.clone(),
                    Some(below) if below == own => Vec::new(),
                    Some(below) => {
                        let mut skin = edge_clip::difference(own, below)?;
                        skin.extend(edge_clip::difference(below, own)?);
                        edge_clip::union_ex(&skin)?
                    }
                };
                if !skin.is_empty() {
                    // What is narrower than a cell is among the walls.
                    let skin = edge_clip::opening(&skin, self.width / 2, Join::MITER)?;
                    self.inside(&skin, across, &mut faces);
                }
                // Half a cell lower than the walls, as the reference has it:
                // a face lies between two layers.
                let z = layer as i64 + up;
                let at = |z: i64| Self::cell(z, self.height);
                Ok([(at(z), walls), (at(z - self.height / 2), faces)])
            })
            .collect::<Result<Vec<_>, ClipError>>()?;
        let levels = layers.len().div_ceil(self.height as usize);
        let mut by_height: std::collections::BTreeMap<i64, Cells> = Default::default();
        for (at, cells) in met.into_iter().flatten() {
            by_height.entry(at).or_default().extend(cells);
        }
        let dilated: std::collections::BTreeMap<i64, Cells> = (by_height.into_par_iter())
            .map(|(at, cells)| {
                let near = (cells.iter())
                    .flat_map(|(x, y)| kernel.across.iter().map(move |(dx, dy)| (x + dx, y + dy)))
                    .collect();
                (at, near)
            })
            .collect();
        Ok((0..levels as i64)
            .into_par_iter()
            .map(|level| {
                (kernel.up())
                    .filter_map(|up| dilated.get(&(level - up)))
                    .flatten()
                    .copied()
                    .collect()
            })
            .collect())
    }

    /// The cells a line runs through (`walkLine`).
    fn along(&self, from: [i64; 2], to: [i64; 2], cells: &mut Cells) {
        let run = [to[0] - from[0], to[1] - from[1]];
        let mut at = from.map(|at| Self::cell(at, self.width));
        let end = to.map(|at| Self::cell(at, self.width));
        cells.insert((at[0], at[1]));
        if at == end {
            return;
        }
        loop {
            // Which way the line next leaves the cell.
            let next = [0, 1]
                .into_iter()
                .filter(|&way| run[way] != 0)
                .map(|way| {
                    let edge = (at[way] + i64::from(run[way] > 0)) * self.width;
                    ((edge - from[way]) as f64 / run[way] as f64, way)
                })
                .reduce(|least, next| if next.0 < least.0 { next } else { least });
            match next {
                Some((along, way)) if along <= 1.0 => at[way] += run[way].signum(),
                _ => return,
            }
            cells.insert((at[0], at[1]));
        }
    }

    /// The cells whose middles are inside `regions` moved by `across`.
    fn inside(&self, regions: &[ExPolygon], across: Coord, cells: &mut Cells) {
        let half = self.width / 2;
        for region in regions {
            // Where each row's middle crosses an edge.
            let mut crossed: std::collections::BTreeMap<i64, Vec<f64>> = Default::default();
            for ring in region.rings() {
                let points = &ring.points;
                for (at, p) in points.iter().enumerate() {
                    let q = points[(at + 1) % points.len()];
                    let (p, q) = if p.y <= q.y { (*p, q) } else { (q, *p) };
                    let (low, high) = (p.y + across, q.y + across);
                    // Rows with their middle from `low` on and below `high`.
                    let first = (low - half).div_euclid(self.width)
                        + i64::from((low - half).rem_euclid(self.width) != 0);
                    for row in first.. {
                        let y = row * self.width + half;
                        if y >= high {
                            break;
                        }
                        let part = (y - low) as f64 / (high - low) as f64;
                        let x = (p.x + across) as f64 + part * (q.x - p.x) as f64;
                        crossed.entry(row).or_default().push(x);
                    }
                }
            }
            for (row, mut at) in crossed {
                at.sort_by(f64::total_cmp);
                for pair in at.as_chunks::<2>().0 {
                    let column = |x: f64| ((x - half as f64) / self.width as f64).ceil() as i64;
                    cells.extend((column(pair[0])..column(pair[1])).map(|column| (column, row)));
                }
            }
        }
    }

    /// One material's beams in `cells`: the first half of each cell for the
    /// first and the second for the other, along the second axis or
    /// `crossed`, along the first (`generateMicrostructure`). Those of cells
    /// in a row are one.
    fn beams(&self, cells: &Cells, side: usize, crossed: bool) -> Vec<ExPolygon> {
        let beam = self.width / 2;
        let from = side as i64 * beam;
        self.rows(cells, crossed, from, from + beam)
    }

    /// Of each cell what lies from `from` to `to` across the row it is in,
    /// the cells of a row in one piece where they are next to each other.
    fn rows(&self, cells: &Cells, crossed: bool, from: Coord, to: Coord) -> Vec<ExPolygon> {
        let mut sorted: Vec<(i64, i64)> = match crossed {
            true => cells.iter().map(|&(x, y)| (y, x)).collect(),
            false => cells.iter().copied().collect(),
        };
        sorted.sort_unstable();
        (sorted.chunk_by(|a, b| a.0 == b.0 && a.1 + 1 == b.1))
            .map(|run| {
                let (row, low, high) = (run[0].0, run[0].1, run[run.len() - 1].1 + 1);
                let (a, b) = (row * self.width + from, row * self.width + to);
                let (low, high) = (low * self.width, high * self.width);
                let corners = match crossed {
                    true => [(low, a), (high, a), (high, b), (low, b)],
                    false => [(a, low), (b, low), (b, high), (a, high)],
                };
                ExPolygon {
                    contour: Polygon {
                        points: corners.map(|(x, y)| Point2 { x, y }).to_vec(),
                    },
                    holes: Vec::new(),
                }
            })
            .collect()
    }
}

/// Where one material is a strip too thin to be keyed by beams beside the
/// other, near beams, it is grown into the other (`handleThinAreas`). Says on
/// which layers.
fn widen_strips(
    of_a: &mut [Vec<ExPolygon>],
    of_b: &mut [Vec<ExPolygon>],
    wall: Coord,
    cells: &[Cells],
    grid: Grid,
    beams: &Beams,
    turn: &Turn,
) -> Result<Vec<bool>, ClipError> {
    let count = of_a.len().min(of_b.len());
    let avoidance = beams.avoidance as i64;
    let detect = beams.width * avoidance + ROUNDING;
    let expand = beams.width * (avoidance - 1) + ROUNDING;
    let near = (cells.par_iter())
        .map(|cells| {
            if cells.is_empty() {
                return Ok(Vec::new());
            }
            let cells = grid.rows(cells, false, 0, grid.width);
            let near = edge_clip::closing(&cells, ROUNDING, Join::MITER)?;
            let near = edge_clip::offset(&near, detect, Join::MITER)?;
            Ok(turn.back(&near))
        })
        .collect::<Result<Vec<_>, ClipError>>()?;
    let wall = wall.max(1);
    (of_a[..count].par_iter_mut())
        .zip(&mut of_b[..count])
        .enumerate()
        .map(|(layer, (a, b))| {
            let near = match near.get(layer / grid.height as usize) {
                Some(near) if !near.is_empty() => near,
                _ => return Ok(false),
            };
            if a.is_empty() || b.is_empty() {
                return Ok(false);
            }
            let large_a = edge_clip::opening(a, detect, Join::MITER)?;
            let large_b = edge_clip::opening(b, detect, Join::MITER)?;
            // A thin strip of one beside what is large of the other.
            let reached = |own: &[ExPolygon], large: &[ExPolygon], other: &[ExPolygon]| {
                let thin = edge_clip::difference(own, large)?;
                if thin.is_empty() || other.is_empty() {
                    return Ok(Vec::new());
                }
                let grown = edge_clip::offset(&thin, expand, Join::MITER)?;
                edge_clip::intersection(&edge_clip::intersection(other, &grown)?, near)
            };
            let reach_a = reached(a, &large_a, &large_b)?;
            let reach_b = reached(b, &large_b, &large_a)?;
            if reach_a.is_empty() && reach_b.is_empty() {
                return Ok(false);
            }
            let (from_a, from_b) = grow_from_the_outside(a, b, detect, wall)?;
            let grown = |reach: &[ExPolygon], from: &[ExPolygon]| {
                let grown = edge_clip::intersection(reach, from)?;
                edge_clip::offset(&grown, ROUNDING, Join::MITER)
            };
            let (into_b, into_a) = (grown(&reach_a, &from_a)?, grown(&reach_b, &from_b)?);
            if into_a.is_empty() && into_b.is_empty() {
                return Ok(false);
            }
            for (own, gains, loses) in [(a, &into_b, &into_a), (b, &into_a, &into_b)] {
                let mut both = std::mem::take(own);
                both.extend(gains.iter().cloned());
                let left = edge_clip::difference(&edge_clip::union_ex(&both)?, loses)?;
                *own = edge_clip::closing(&left, wall / 4, Join::MITER)?;
            }
            Ok(true)
        })
        .collect()
}

/// What of `a` and `b` lies along the outside of both, grown inwards square
/// to it by `far` in steps of a wall, neither into what the other has
/// grown (`growBorderAreasPerpendicular`).
fn grow_from_the_outside(
    a: &[ExPolygon],
    b: &[ExPolygon],
    far: Coord,
    wall: Coord,
) -> Result<(Vec<ExPolygon>, Vec<ExPolygon>), ClipError> {
    let mut both = edge_clip::offset(a, wall, Join::MITER)?;
    both.extend(edge_clip::offset(b, wall, Join::MITER)?);
    let shrunk = edge_clip::offset(&edge_clip::union_ex(&both)?, -2 * wall, Join::MITER)?;
    let mut from_a = edge_clip::difference(a, &shrunk)?;
    let mut from_b = edge_clip::difference(b, &shrunk)?;
    for _ in 0..far / wall + 2 {
        let grown_a = edge_clip::offset(&from_a, wall, Join::MITER)?;
        let grown_b = edge_clip::offset(&from_b, wall, Join::MITER)?;
        from_a = edge_clip::difference(&grown_a, &grown_b)?;
        from_b = edge_clip::difference(&grown_b, &grown_a)?;
    }
    Ok((from_a, from_b))
}

#[cfg(test)]
mod tests;
