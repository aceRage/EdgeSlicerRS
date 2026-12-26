//! The empty cavity inside a part that is printed as a shell of even
//! thickness (`hollow_interior`): the reference's hollower for FDM
//! (FDMHollowing.cpp `hollow_volume_slices`), which stands on its resin
//! hollower (SLA/Hollowing.cpp `generate_interior`).
//!
//! The cavity is every point within [`CLOSING_DISTANCE`] of a point that is
//! `thickness` + [`CLOSING_DISTANCE`] or more from the part's surface: the
//! surface moved in by the thickness, its details narrower than about the
//! closing distance filled in, so that thin features stay solid.
//!
//! The reference hands the distance field and its surfaces to OpenVDB:
//! `meshToVolume`, a rebuild about the level the thickness and the closing
//! distance in, `volumeToMesh` the closing distance back out. Here the same
//! two steps are done with exact distances to the triangles, on the same
//! grid (5.75 points to the millimetre), and only near the surface looked
//! for: the distance changes by no more than one goes, so a block of the
//! grid whose middle is farther from it than its corners are from the
//! middle is passed over whole. A surface is taken from the field as
//! OpenVDB takes it, a point in each cell it crosses (see
//! [`crate::remesh`]).

use rayon::prelude::*;
use rustc_hash::FxHashMap;

use crate::{
    Mesh,
    raycast::Tree,
    simplify::Cancelled,
    split::{pieces, split},
};

/// `HOLLOWING_CLOSING_DISTANCE`: the fillet kept between shell and cavity,
/// in mm. A cavity forms only where the part is deeper than the thickness
/// and this together.
pub const CLOSING_DISTANCE: f64 = 2.0;

/// Grid points to the millimetre: `MIN_OVERSAMPL + (MAX_OVERSAMPL -
/// MIN_OVERSAMPL) * quality`, the quality 0.5 (FDMHollowing.cpp).
const SCALE: f64 = 5.75;

/// OpenVDBUtils.cpp `mesh_to_grid`: a shell of less volume (flat, or inside
/// out, a void of the part's own) is left out.
const EPSILON: f64 = 1e-4;

/// A part's cavity.
#[derive(Clone, Debug)]
pub struct Cavity {
    /// Its surface, wound outward: sliced as a solid, it is what is cut out
    /// of the part.
    pub mesh: Mesh,
    /// How many separate bodies the part is made of.
    pub bodies: usize,
    /// How many of them have a cavity; the rest are too thin and stay
    /// solid.
    pub hollowed: usize,
}

/// The cavity a shell `thickness` mm thick leaves in `mesh`; none where
/// the part is too thin for one.
pub fn cavity(
    mesh: &Mesh,
    thickness: f64,
    cancel: &(dyn Fn() -> bool + Sync),
) -> Result<Option<Cavity>, Cancelled> {
    let mut bodies: Vec<Mesh> = (pieces(mesh).into_iter())
        .filter(|body| body.signed_volume() >= EPSILON)
        .collect();
    if bodies.is_empty() && !mesh.triangles.is_empty() {
        // Nothing of it holds a volume by itself: hollowed as it is.
        bodies.push(mesh.clone());
    }
    let solid = Solid::of(&bodies);
    let deep = thickness + CLOSING_DISTANCE;
    // The core: what lies deep enough. Then all that is near it.
    let core = level(
        solid.bounds,
        &|p, asked| solid.depth(p, asked),
        &|depth| deep - depth,
        cancel,
    )?;
    if core.triangles.is_empty() {
        return Ok(None);
    }
    let round = Tree::new(&core);
    let grown = core.bounds().map(|(low, high)| {
        (
            low.map(|c| f64::from(c) - CLOSING_DISTANCE),
            high.map(|c| f64::from(c) + CLOSING_DISTANCE),
        )
    });
    let made = level(
        grown,
        &|p, asked| {
            let (off, near) = round.distance(p, asked.at_most, asked.near);
            let within = (asked.inside).unwrap_or_else(|| solid.depth(p, Asked::NOTHING).0 >= deep);
            (if within { off } else { -off }, near)
        },
        &|depth| -CLOSING_DISTANCE - depth,
        cancel,
    )?;
    if made.triangles.is_empty() {
        return Ok(None);
    }
    let holes = split(&made);
    let hollowed = (bodies.iter())
        .filter(|body| {
            let Some((low, high)) = body.bounds() else {
                return false;
            };
            let mut round = None;
            holes.iter().any(|hole| {
                (hole.vertices.first()).is_some_and(|at| {
                    (0..3).all(|c| at[c] > low[c] && at[c] < high[c])
                        && inside(
                            round.get_or_insert_with(|| Tree::new(body)),
                            at.map(f64::from),
                        )
                })
            })
        })
        .count();
    Ok(Some(Cavity {
        mesh: made,
        bodies: bodies.len(),
        hollowed,
    }))
}

/// Whether a point is inside a mesh: two of three rays say so.
fn inside(tree: &Tree, p: [f64; 3]) -> bool {
    (0..3)
        .filter(|&axis| tree.winding(hair(p, axis), axis) > 0)
        .count()
        >= 2
}

/// A point moved by a hair across a ray, so that the ray does not run
/// through a corner or along an edge.
fn hair(mut p: [f64; 3], axis: usize) -> [f64; 3] {
    p[(axis + 1) % 3] += 1.234_567e-6;
    p[(axis + 2) % 3] += 2.718_281e-6;
    p
}

/// A part's bodies as one, to ask how deep a point lies in it.
struct Solid {
    /// The surface; more than one where bodies overlap and could not be
    /// made one.
    trees: Vec<Tree>,
    bounds: Option<([f64; 3], [f64; 3])>,
}

impl Solid {
    fn of(bodies: &[Mesh]) -> Self {
        let boxes: Vec<_> = bodies.iter().filter_map(Mesh::bounds).collect();
        let bounds = (boxes.iter().copied())
            .reduce(|(low, high), (l, h)| {
                (
                    std::array::from_fn(|c| low[c].min(l[c])),
                    std::array::from_fn(|c| high[c].max(h[c])),
                )
            })
            .map(|(low, high)| (low.map(f64::from), high.map(f64::from)));
        let meets = |a: usize, b: usize| {
            (0..3).all(|c| boxes[a].0[c] <= boxes[b].1[c] && boxes[b].0[c] <= boxes[a].1[c])
        };
        let all = |bodies: &[Mesh]| {
            let mut whole = Mesh::default();
            for body in bodies {
                whole.append(body, &crate::Transform::IDENTITY);
            }
            whole
        };
        let apart = (0..boxes.len()).all(|a| (0..a).all(|b| !meets(a, b)));
        // The reference joins the bodies' fields and rebuilds the field from
        // the surface they then have (`csgUnion`, `levelSetRebuild`), so
        // that what lies inside another body is no surface.
        let trees = if apart {
            vec![Tree::new(&all(bodies))]
        } else {
            match united(bodies) {
                Some(one) => vec![Tree::new(&one)],
                None => bodies.iter().map(Tree::new).collect(),
            }
        };
        Solid { trees, bounds }
    }

    /// How deep a point lies in the part, in mm, less than nothing outside
    /// it, and the triangle it is nearest to.
    fn depth(&self, p: [f64; 3], asked: Asked) -> (f64, Option<u32>) {
        let of = |tree: &Tree, asked: Asked| {
            let (off, near) = tree.distance(p, asked.at_most, asked.near);
            let within = asked.inside.unwrap_or_else(|| inside(tree, p));
            (if within { off } else { -off }, near)
        };
        match self.trees.as_slice() {
            [one] => of(one, asked),
            several => {
                // Whose triangle, and which body's side, is not kept.
                let bare = Asked {
                    at_most: asked.at_most,
                    ..Asked::NOTHING
                };
                let deepest = (several.iter().map(|tree| of(tree, bare).0)).reduce(f64::max);
                (deepest.unwrap_or(-asked.at_most), None)
            }
        }
    }
}

/// What is known of a point before its depth in a solid is worked out.
#[derive(Clone, Copy, Debug)]
struct Asked {
    /// As far as it can be from the solid's surface, in mm.
    at_most: f64,
    /// Whether it is inside.
    inside: Option<bool>,
    /// The triangle a point close by is nearest to.
    near: Option<u32>,
}

impl Asked {
    const NOTHING: Asked = Asked {
        at_most: f64::INFINITY,
        inside: None,
        near: None,
    };
}

/// Bodies that overlap, as one; none where they can't be.
fn united(bodies: &[Mesh]) -> Option<Mesh> {
    let mut one = bodies.first()?.clone();
    for body in &bodies[1..] {
        one = crate::boolean::boolean(&one, body, crate::boolean::Op::Union).ok()?;
    }
    Some(one)
}

type Key = [i32; 3];

/// Points along a side of a brick of the grid.
const BRICK: i32 = 8;
const POINTS: usize = (BRICK * BRICK * BRICK) as usize;
/// The side, in points, of the blocks the box is first cut into.
const BLOCK: i32 = 64;
/// Within how many grid steps of the surface each point has its value: the
/// farthest a corner can be from it in a cell it crosses (√3), and a hair.
const REACH: f64 = 1.75;

fn place(p: Key) -> (Key, usize) {
    let l = p.map(|c| c.rem_euclid(BRICK));
    (
        p.map(|c| c.div_euclid(BRICK)),
        (l[0] + BRICK * (l[1] + BRICK * l[2])) as usize,
    )
}

/// How deep a point lies in a solid, in mm, less than nothing outside it,
/// and the triangle of its surface that is nearest.
type Depth<'a> = dyn Fn([f64; 3], Asked) -> (f64, Option<u32>) + Sync + 'a;

/// The surface at one distance from a solid's own, in millimetres, wound
/// outward: `off` tells from a point's depth in the solid how far outside
/// the wanted surface it is (less than nothing inside it), a millimetre for
/// each millimetre.
fn level(
    bounds: Option<([f64; 3], [f64; 3])>,
    depth: &Depth<'_>,
    off: &(dyn Fn(f64) -> f64 + Sync),
    cancel: &(dyn Fn() -> bool + Sync),
) -> Result<Mesh, Cancelled> {
    let Some((low, high)) = bounds else {
        return Ok(Mesh::default());
    };
    let low = low.map(|c| ((c * SCALE).floor() as i32 - 2).div_euclid(BLOCK));
    let high = high.map(|c| ((c * SCALE).ceil() as i32 + 2).div_euclid(BLOCK));
    let mut blocks = Vec::new();
    for z in low[2]..=high[2] {
        for y in low[1]..=high[1] {
            blocks.extend((low[0]..=high[0]).map(|x| [x * BLOCK, y * BLOCK, z * BLOCK]));
        }
    }
    let bricks: Vec<Brick> = (blocks.par_iter())
        .map(|&corner| {
            let mut sieve = Sieve {
                depth,
                off,
                found: Vec::new(),
                brick: None,
            };
            if !cancel() {
                sieve.sift(corner, BLOCK, Asked::NOTHING);
            }
            sieve.found
        })
        .flatten_iter()
        .collect();
    if cancel() {
        return Err(Cancelled);
    }
    Ok(surface(&bricks))
}

/// A brick of the grid and how far its points are from the surface, in grid
/// steps, less than nothing inside; NaN for those not near it.
type Brick = (Key, Box<[f32; POINTS]>);

/// The search for the grid's points near a surface.
struct Sieve<'a> {
    depth: &'a Depth<'a>,
    off: &'a (dyn Fn(f64) -> f64 + Sync),
    found: Vec<Brick>,
    /// The brick being filled.
    brick: Option<Box<[f32; POINTS]>>,
}

impl Sieve<'_> {
    /// Works out the points near the surface in the block of side `side` at
    /// `corner`, halving it as long as the surface may be in it; `asked` is
    /// what is known of its middle.
    fn sift(&mut self, corner: Key, side: i32, asked: Asked) {
        // From the middle of its points to the farthest of them.
        let half = f64::from(side - 1) / 2.0;
        let across = half * 3f64.sqrt();
        let middle = corner.map(|c| (f64::from(c) + half) / SCALE);
        let (depth, near) = (self.depth)(middle, asked);
        let here = (self.off)(depth) * SCALE;
        if side == 1 {
            if let Some(brick) = &mut self.brick {
                brick[place(corner).1] = here as f32;
            }
            return;
        }
        if here.abs() > across + REACH {
            return;
        }
        // No point of it is across the solid's own surface from its middle.
        let inside = (asked.inside).or((depth.abs() * SCALE > across).then_some(depth > 0.0));
        // The middles of its eight halves are this far from this one, and so
        // no farther than that from what this one is `depth` from.
        let next = side / 2;
        let step = f64::from(next) / 2.0 * 3f64.sqrt() / SCALE;
        let asked = Asked {
            at_most: depth.abs() + step + 1e-6,
            inside,
            near,
        };
        let fresh = side == BRICK;
        if fresh {
            self.brick = Some(Box::new([f32::NAN; POINTS]));
        }
        for k in 0..8 {
            let half = [0, 1, 2].map(|i| corner[i] + next * ((k >> i) & 1));
            self.sift(half, next, asked);
        }
        if fresh && let Some(brick) = self.brick.take() {
            self.found.push((place(corner).0, brick));
        }
    }
}

/// What the corners of a cell inside the surface, a bit each, say of it:
/// how many pieces of the surface cross it, and which of them each of its
/// twelve edges is crossed by (by axis and the other two bits of its lower
/// corner; 255 for none).
fn crossed(corners: u8) -> (usize, [u8; 12]) {
    let is_in = |k: usize| corners >> k & 1 == 1;
    // The corners inside, joined along the cell's edges.
    let mut piece = [u8::MAX; 8];
    let mut count = 0;
    for start in 0..8 {
        if !is_in(start) || piece[start] != u8::MAX {
            continue;
        }
        let mut stack = vec![start];
        piece[start] = count;
        while let Some(k) = stack.pop() {
            for n in [k ^ 1, k ^ 2, k ^ 4] {
                if is_in(n) && piece[n] == u8::MAX {
                    piece[n] = count;
                    stack.push(n);
                }
            }
        }
        count += 1;
    }
    let mut edges = [u8::MAX; 12];
    for axis in 0..3 {
        for slot in 0..4 {
            let k = lower_corner(axis, slot);
            let n = k | 1 << axis;
            if is_in(k) != is_in(n) {
                edges[axis * 4 + slot] = piece[if is_in(k) { k } else { n }];
            }
        }
    }
    (usize::from(count), edges)
}

/// The corner the edge along `axis` starts from, by the other two bits.
fn lower_corner(axis: usize, slot: usize) -> usize {
    (slot & 1) << ((axis + 1) % 3) | (slot >> 1) << ((axis + 2) % 3)
}

/// The surface through the grid's values (in grid steps): a point in each
/// cell it crosses, at the mean of where it crosses the cell's edges (one
/// for each piece of it), and across each grid edge it crosses the points
/// of the four cells round it, as two triangles.
fn surface(bricks: &[Brick]) -> Mesh {
    let at: FxHashMap<Key, usize> = (bricks.iter().enumerate())
        .map(|(index, (key, _))| (*key, index))
        .collect();
    let table: Vec<(usize, [u8; 12])> = (0..=255).map(crossed).collect();
    let points = |key: &Key| {
        let key = *key;
        (0..BRICK).flat_map(move |z| {
            (0..BRICK).flat_map(move |y| {
                (0..BRICK)
                    .map(move |x| [key[0] * BRICK + x, key[1] * BRICK + y, key[2] * BRICK + z])
            })
        })
    };
    let step = |p: Key, k: usize| -> Key { std::array::from_fn(|i| p[i] + (k >> i & 1) as i32) };
    // Each brick's cells, by their lowest corner: which corners are inside,
    // and the first of its points among the brick's.
    type Cells = (Vec<(u8, u32)>, Vec<[f32; 3]>);
    let cells: Vec<Cells> = bricks
        .par_iter()
        .map(|(key, own)| {
            let mut out = vec![(0u8, 0u32); POINTS];
            let mut made: Vec<[f32; 3]> = Vec::new();
            for (index, p) in points(key).enumerate() {
                if own[index].is_nan() {
                    continue;
                }
                let mut corners = [0f32; 8];
                for (k, value) in corners.iter_mut().enumerate() {
                    let (brick, place) = place(step(p, k));
                    *value = if brick == *key {
                        own[place]
                    } else {
                        at.get(&brick)
                            .map_or(f32::NAN, |&other| bricks[other].1[place])
                    };
                }
                if corners.iter().any(|value| value.is_nan()) {
                    continue;
                }
                let bits = (corners.iter().enumerate())
                    .fold(0u8, |bits, (k, value)| bits | u8::from(*value < 0.0) << k);
                if bits == 0 || bits == 255 {
                    continue;
                }
                out[index] = (bits, made.len() as u32);
                let (pieces, edges) = &table[usize::from(bits)];
                let mut sums = [([0f64; 3], 0u32); 4];
                for axis in 0..3 {
                    for slot in 0..4 {
                        let piece = edges[axis * 4 + slot];
                        if piece == u8::MAX {
                            continue;
                        }
                        let k = lower_corner(axis, slot);
                        let (a, b) = (f64::from(corners[k]), f64::from(corners[k | 1 << axis]));
                        let sum = &mut sums[usize::from(piece)];
                        for c in 0..3 {
                            sum.0[c] += (k >> c & 1) as f64;
                        }
                        sum.0[axis] += a / (a - b);
                        sum.1 += 1;
                    }
                }
                made.extend(sums[..*pieces].iter().map(|(sum, count)| {
                    std::array::from_fn(|c| {
                        ((f64::from(p[c]) + sum[c] / f64::from(*count)) / SCALE) as f32
                    })
                }));
            }
            (out, made)
        })
        .collect();
    let mut first = Vec::with_capacity(cells.len());
    let mut vertices = Vec::new();
    for (_, made) in &cells {
        first.push(vertices.len() as u32);
        vertices.extend_from_slice(made);
    }
    let triangles: Vec<[u32; 3]> = bricks
        .par_iter()
        .map(|(key, own)| {
            let mut made = Vec::new();
            for (index, p) in points(key).enumerate() {
                let here = own[index];
                // No value, no surface near.
                if here.is_nan() || here.abs() > 1.0 {
                    continue;
                }
                for axis in 0..3 {
                    // The four cells round the edge from here along the axis,
                    // counter-clockwise about it.
                    let (b, c) = ((axis + 1) % 3, (axis + 2) % 3);
                    let mut quad = [0u32; 4];
                    let crossed = [(1, 1), (0, 1), (0, 0), (1, 0)].iter().zip(&mut quad).all(
                        |(&(db, dc), corner)| {
                            let mut cell = p;
                            cell[b] -= db as i32;
                            cell[c] -= dc as i32;
                            let (brick, place) = place(cell);
                            let Some(&brick) = at.get(&brick) else {
                                return false;
                            };
                            let (bits, start) = cells[brick].0[place];
                            let piece = table[usize::from(bits)].1[axis * 4 + db + 2 * dc];
                            *corner = first[brick] + start + u32::from(piece);
                            piece != u8::MAX
                        },
                    );
                    if !crossed {
                        continue;
                    }
                    if here >= 0.0 {
                        quad.reverse();
                    }
                    made.push([quad[0], quad[1], quad[2]]);
                    made.push([quad[2], quad[3], quad[0]]);
                }
            }
            made
        })
        .flatten_iter()
        .collect();
    Mesh {
        vertices,
        triangles,
    }
}

#[cfg(test)]
mod tests;
