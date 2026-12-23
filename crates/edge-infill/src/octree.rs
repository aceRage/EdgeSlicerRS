//! Adaptive and support cubic: a cubic pattern whose cells are halved,
//! again and again, where the part's surface passes through them, so that
//! it is dense along the walls and open in the middle; support cubic
//! halves them only at what hangs over. A port of FillAdaptive.cpp
//! (`build_octree`, `generate_infill_lines_recursive`).
//!
//! The cells are cubes stood on a corner. The tree is built with the part
//! turned so that they lie square, and then turned back; a layer cuts the
//! three walls that halve each cube in a line apiece.

use std::sync::Arc;

use edge_clip::ClipError;
use edge_geom::{Coord, ExPolygon, Point2, UNITS_PER_MM};
use rayon::prelude::*;

use crate::fill::Frame;

type V3 = [f64; 3];
/// Three corners, in mm.
pub type Triangle = [V3; 3];

/// libslic3r's `EPSILON`.
const EPSILON: f64 = 1e-4;

/// How far inside a part, in mm, its surface is taken to belong to the
/// body there.
const INSET: f64 = 0.2;

/// How the cubes stand on a corner: turns about x, y and z.
const TURNS: V3 = [
    5.0 * std::f64::consts::PI / 4.0,
    215.264 * std::f64::consts::PI / 180.0,
    std::f64::consts::PI / 6.0,
];

/// The order a line of each direction passes a cube's eight parts in, so
/// that its pieces come one after the other.
const ORDER: [[usize; 8]; 3] = [
    [2, 3, 0, 1, 6, 7, 4, 5],
    [4, 0, 6, 2, 5, 1, 7, 3],
    [1, 5, 0, 4, 3, 7, 2, 6],
];

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// The turn from the cubes' own frame to the part's (`transform_to_world`);
/// its inverse is its transpose.
fn to_world() -> [V3; 3] {
    let ((sx, cx), (sy, cy), (sz, cz)) =
        (TURNS[0].sin_cos(), TURNS[1].sin_cos(), TURNS[2].sin_cos());
    [
        [cz * cy, cz * sy * sx - sz * cx, cz * sy * cx + sz * sx],
        [sz * cy, sz * sy * sx + cz * cx, sz * sy * cx - cz * sx],
        [-sy, cy * sx, cy * cx],
    ]
}

fn turn(by: &[V3; 3], v: V3) -> V3 {
    [dot(by[0], v), dot(by[1], v), dot(by[2], v)]
}

fn turn_back(by: &[V3; 3], v: V3) -> V3 {
    [0, 1, 2].map(|k| by[0][k] * v[0] + by[1][k] * v[1] + by[2][k] * v[2])
}

/// A cube of some size, all lengths in mm (`CubeProperties`).
#[derive(Clone, Copy, Debug)]
struct Size {
    edge: f64,
    /// How tall it stands on its corner.
    height: f64,
    /// Across a face.
    diagonal: f64,
    /// How far from its middle, up or down and sideways, its walls' lines
    /// are drawn at most.
    line_z: f64,
    line_xy: f64,
}

impl Size {
    fn of(edge: f64) -> Self {
        Size {
            edge,
            height: edge * 3f64.sqrt(),
            diagonal: edge * 2f64.sqrt(),
            line_z: edge / 3f64.sqrt(),
            line_xy: edge / 6f64.sqrt(),
        }
    }
}

#[derive(Clone, Debug)]
struct Cube {
    centre: V3,
    /// Its eight parts by number, 0 for one that is not there: the whole
    /// is part of nothing.
    parts: [u32; 8],
}

/// The cubes a part is filled with, the whole first.
#[derive(Clone, Debug)]
pub struct Octree {
    cubes: Vec<Cube>,
    /// From the smallest cubes to the whole.
    sizes: Vec<Size>,
}

impl Octree {
    /// The tree of a part of these `triangles`, whose smallest cubes lay
    /// their lines `spacing` apart. `spanned` are more triangles to halve
    /// cubes at: the solid fill laid as a bridge over sparse fill, which
    /// wants lines beneath. With `overhangs_only` the part's own triangles
    /// count only where they face up by more than 45° (support cubic).
    pub fn new(
        triangles: &[Triangle],
        spanned: &[Triangle],
        spacing: f64,
        overhangs_only: bool,
    ) -> Octree {
        assert!(spacing > 0.0, "sparse lines some way apart");
        let world = to_world();
        // Kept as the reference keeps them, in single precision.
        let turned: Vec<Triangle> = triangles
            .iter()
            .map(|corners| corners.map(|v| turn_back(&world, v).map(|x| f64::from(x as f32))))
            .collect();
        let (mut low, mut high) = ([f64::MAX; 3], [f64::MIN; 3]);
        for corner in turned.iter().flatten() {
            for k in 0..3 {
                low[k] = low[k].min(corner[k]);
                high[k] = high[k].max(corner[k]);
            }
        }
        if turned.is_empty() {
            (low, high) = ([0.0; 3], [0.0; 3]);
        }
        let centre = [0, 1, 2].map(|k| 0.5 * (low[k] + high[k]));
        let widest = (0..3).map(|k| high[k] - low[k]).fold(0.0, f64::max) + EPSILON;
        // The sizes double until one holds the part; two at least, or
        // nothing would be halved at all.
        let mut sizes = vec![Size::of(2.0 * spacing)];
        while sizes.len() < 2 || sizes[sizes.len() - 1].edge <= widest {
            sizes.push(Size::of(2.0 * sizes[sizes.len() - 1].edge));
        }
        let mut tree = Octree {
            cubes: vec![Cube {
                centre,
                parts: [0; 8],
            }],
            sizes,
        };
        let top = tree.sizes.len() - 1;
        let half = 0.5 * tree.sizes[top].edge;
        let around = (centre.map(|x| x - half), centre.map(|x| x + half));
        let up = turn_back(&world, [0.0, 0.0, 1.0]);
        for triangle in &turned {
            let [a, b, c] = *triangle;
            let normal = cross(sub(b, a), sub(c, b));
            if !overhangs_only || dot(normal, up) > 0.707 * dot(normal, normal).sqrt() {
                tree.halve(triangle, 0, around, top);
            }
        }
        for triangle in spanned {
            let triangle = triangle.map(|v| turn_back(&world, v));
            tree.halve(&triangle, 0, around, top);
        }
        for cube in &mut tree.cubes {
            cube.centre = turn(&world, cube.centre);
        }
        tree
    }

    /// Halves `cube`, `around` its outside, where `triangle` passes through
    /// it, down to the smallest size (`Octree::insert_triangle`).
    fn halve(&mut self, triangle: &Triangle, cube: usize, around: (V3, V3), depth: usize) {
        let depth = depth - 1;
        let centre = self.cubes[cube].centre;
        for part in 0..8 {
            // A little to spare all round: rather a cube too many than a
            // triangle missed.
            let far = [part & 1 != 0, part & 2 != 0, part & 4 != 0];
            let (mut low, mut high) = around;
            for k in 0..3 {
                if far[k] {
                    low[k] = centre[k] - EPSILON;
                } else {
                    high[k] = centre[k] + EPSILON;
                }
            }
            if !meets(triangle, (low, high)) {
                continue;
            }
            if self.cubes[cube].parts[part] == 0 {
                let step = self.sizes[depth].edge / 2.0;
                self.cubes[cube].parts[part] = self.cubes.len() as u32;
                self.cubes.push(Cube {
                    centre: [0, 1, 2].map(|k| centre[k] + if far[k] { step } else { -step }),
                    parts: [0; 8],
                });
            }
            if depth > 0 {
                let within = self.cubes[cube].parts[part] as usize;
                self.halve(triangle, within, (low, high), depth);
            }
        }
    }

    /// The pattern's lines at height `z`, in scaled units from where the
    /// part's coordinates start: the walls of all cubes it cuts, pieces
    /// end to end made one.
    pub fn lines(&self, z: f64) -> Vec<(Point2, Point2)> {
        let mut out = Vec::new();
        for (way, order) in ORDER.iter().enumerate() {
            let angle = [0.0, 2.0, -2.0][way] * std::f64::consts::FRAC_PI_3;
            let mut sweep = Sweep {
                tree: self,
                z,
                order,
                turn: (angle.cos(), angle.sin()),
                open: vec![None; (1 << self.sizes.len()) - 1],
                done: Vec::new(),
            };
            sweep.pass(0, 0, self.sizes.len() - 1);
            out.append(&mut sweep.done);
            out.extend(sweep.open.into_iter().flatten());
        }
        out
    }
}

/// One direction's lines being drawn on a layer (`FillContext`).
struct Sweep<'a> {
    tree: &'a Octree,
    z: f64,
    order: &'a [usize; 8],
    /// The cosine and sine of the direction.
    turn: (f64, f64),
    /// The line last drawn on each wall that halves a cube, which the next
    /// cube along carries on.
    open: Vec<Option<(Point2, Point2)>>,
    done: Vec<(Point2, Point2)>,
}

impl Sweep<'_> {
    fn pass(&mut self, cube: usize, wall: usize, depth: usize) {
        let cube = &self.tree.cubes[cube];
        let size = self.tree.sizes[depth];
        let above = self.z - cube.centre[2];
        if above.abs() > size.height / 2.0 {
            return;
        }
        if above.abs() < size.line_z {
            let reach = 0.5 * size.diagonal * (size.line_z - above.abs()) / size.line_z;
            let aside = size.line_xy - (size.line_z + above) / 2f64.sqrt();
            let (cos, sin) = self.turn;
            let place = |along: f64| Point2 {
                x: ((cos * along - sin * aside + cube.centre[0]) * UNITS_PER_MM) as Coord,
                y: ((sin * along + cos * aside + cube.centre[1]) * UNITS_PER_MM) as Coord,
            };
            let (from, to) = (place(reach), place(-reach));
            match &mut self.open[wall] {
                // Within a micron of the last piece's end it goes on.
                Some(last)
                    if (from.x - last.1.x).abs() <= 1000 && (from.y - last.1.y).abs() <= 1000 =>
                {
                    last.1 = to;
                }
                last => self.done.extend(last.replace((from, to))),
            }
        }
        for (at, &part) in self.order.iter().enumerate() {
            let part = cube.parts[part] as usize;
            if part != 0 {
                self.pass(part, 2 * wall + 1 + at / 4, depth - 1);
            }
        }
    }
}

/// Whether a triangle and a box share more than their edges
/// (`triangle_AABB_intersects`): no axis tells them apart.
fn meets(triangle: &Triangle, (low, high): (V3, V3)) -> bool {
    let [a, b, c] = *triangle;
    for k in 0..3 {
        if a[k].min(b[k]).min(c[k]) >= high[k] || a[k].max(b[k]).max(c[k]) <= low[k] {
            return false;
        }
    }
    let centre = [0, 1, 2].map(|k| (low[k] + high[k]) * 0.5);
    let half = sub(high, centre);
    let sides = [sub(b, a), sub(c, a), sub(c, b)];
    let from = [sub(a, centre), sub(b, centre), sub(c, centre)];
    let normal = cross(sides[0], sides[1]);
    if dot(normal, from[0]).abs() >= dot(half, normal.map(f64::abs)).abs() {
        return false;
    }
    // Square to each side of the triangle and each of the box. A side's
    // two ends lie alike on such an axis: one of them and the third corner
    // span the triangle.
    for (side, (one, other)) in sides.iter().zip([(0, 2), (0, 1), (0, 1)]) {
        for k in 0..3 {
            let (i, j) = ((k + 1) % 3, (k + 2) % 3);
            let along = |v: V3| side[i] * v[j] - side[j] * v[i];
            let (first, second) = (along(from[one]), along(from[other]));
            let middle = (first + second) * 0.5;
            let reach = half[i] * side[j].abs() + half[j] * side[i].abs();
            if reach + (middle - first).abs() < middle.abs() {
                return false;
            }
        }
    }
    true
}

/// How the lines of a region's octree pattern lie.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OctreeSpacing {
    /// Between the lines of the smallest cubes, in mm.
    pub lines: f64,
    /// Support cubic: dense under what hangs over, and not along the walls.
    pub overhangs_only: bool,
}

/// What an object's trees are made from.
pub struct OctreeObject {
    /// The object as its surfaces know it.
    pub frame: Frame,
    /// Its shells that share no corner, in mm from the frame's origin and
    /// from the object's foot.
    pub pieces: Vec<Vec<Triangle>>,
    /// Its solid fill that is laid as a bridge over sparse fill, by layer
    /// and by where a point of it lies on the plate, as triangles at the
    /// height of the layer's underside.
    pub spanned: Vec<(usize, Point2, Vec<Triangle>)>,
    /// How its regions lay such patterns.
    pub spacings: Vec<OctreeSpacing>,
}

/// Triangles that cover `area` at the height `z`, in mm from `origin`, for
/// [`OctreeObject::spanned`].
///
/// A tree only asks where the area is, so any triangles over it do, and
/// there is no area this cannot cover: one whose outline touches or crosses
/// itself, as rounding to a nanometre leaves the end of a thin sliver, is
/// covered where it winds round (the reference's tessellator takes such
/// too, `triangulate_expolygon_3d`). It is cut level with every corner into
/// pieces between two sides, each as tall as the same two sides bound it.
pub fn flat_triangles(area: &ExPolygon, origin: Point2, z: f64) -> Vec<Triangle> {
    // Each side from its lower to its upper end, and which way it ran.
    struct Side {
        low: Point2,
        high: Point2,
        up: i32,
    }
    impl Side {
        fn x_at(&self, y: f64) -> f64 {
            let rise = (self.high.y - self.low.y) as f64;
            let share = (y - self.low.y as f64) / rise;
            self.low.x as f64 + share * (self.high.x - self.low.x) as f64
        }
    }
    let mut sides: Vec<Side> = Vec::new();
    for ring in area.rings() {
        for (at, &from) in ring.points.iter().enumerate() {
            let to = ring.points[(at + 1) % ring.points.len()];
            if from.y != to.y {
                let (low, high, up) = if from.y < to.y {
                    (from, to, 1)
                } else {
                    (to, from, -1)
                };
                sides.push(Side { low, high, up });
            }
        }
    }
    sides.sort_by_key(|side| (side.low.y, side.low.x, side.high.y, side.high.x, side.up));
    let mut levels: Vec<Coord> = (sides.iter())
        .flat_map(|side| [side.low.y, side.high.y])
        .collect();
    levels.sort_unstable();
    levels.dedup();

    let mut out = Vec::new();
    let mut lay = |left: &Side, right: &Side, from: Coord, to: Coord| {
        let corner = |side: &Side, y: Coord| {
            [
                (side.x_at(y as f64) - origin.x as f64) / UNITS_PER_MM,
                (y - origin.y) as f64 / UNITS_PER_MM,
                z,
            ]
        };
        let [a, b] = [left, right].map(|side| corner(side, from));
        let [d, c] = [left, right].map(|side| corner(side, to));
        out.extend(
            [[a, b, c], [a, c, d]]
                .into_iter()
                .filter(|[a, b, c]| a != b && b != c && a != c),
        );
    };
    // The pieces that go on, by their sides, with where each began.
    let mut open: Vec<(usize, usize, Coord)> = Vec::new();
    let mut across: Vec<usize> = Vec::new();
    let mut next = 0;
    for band in levels.windows(2) {
        let [from, to] = [band[0], band[1]];
        across.retain(|side| sides[*side].high.y > from);
        while next < sides.len() && sides[next].low.y == from {
            across.push(next);
            next += 1;
        }
        let middle = 0.5 * (from as f64 + to as f64);
        across.sort_by(|a, b| {
            (sides[*a].x_at(middle).total_cmp(&sides[*b].x_at(middle))).then(a.cmp(b))
        });
        // An outline runs anticlockwise: down its left side.
        let mut now = Vec::with_capacity(open.len());
        let (mut round, mut left) = (0, 0);
        for &side in &across {
            let before = round;
            round -= sides[side].up;
            if before <= 0 && round > 0 {
                left = side;
            } else if before > 0 && round <= 0 {
                now.push((left, side));
            }
        }
        let mut going = Vec::with_capacity(now.len());
        for (left, right) in now {
            let began = (open
                .iter()
                .position(|piece| (piece.0, piece.1) == (left, right)))
            .map_or(from, |at| open.swap_remove(at).2);
            going.push((left, right, began));
        }
        for (left, right, began) in std::mem::replace(&mut open, going) {
            lay(&sides[left], &sides[right], began, from);
        }
    }
    if let Some(&top) = levels.last() {
        for (left, right, began) in open {
            lay(&sides[left], &sides[right], began, top);
        }
    }
    out
}

/// Each layer's outlines of an object, with the body each is of.
type Islands = Vec<Vec<(ExPolygon, usize)>>;

#[derive(Debug)]
struct ObjectTrees {
    frame: Frame,
    /// Empty for an object of one body.
    islands: Islands,
    /// By how the lines lie: the tree of each body with one of its own,
    /// and the whole object's, for what has none.
    trees: Vec<(OctreeSpacing, Vec<Option<Octree>>, Option<Octree>)>,
}

/// The trees of all objects on a plate, for [`crate::FillParams::octree`].
#[derive(Debug, Default)]
pub struct Octrees {
    objects: Vec<ObjectTrees>,
}

impl Octrees {
    /// Builds every object's trees. `outlines` are the plate's layers,
    /// `tops` the height of each one's top over the objects' feet.
    ///
    /// An object of several bodies that nowhere touch has a tree for each,
    /// as if each were sliced by itself (PrintObject.cpp
    /// `prepare_adaptive_infill_data`).
    pub fn build(
        objects: &[OctreeObject],
        outlines: &[&[ExPolygon]],
        tops: &[f64],
        object_of: &(dyn Fn(Point2) -> Option<Frame> + Sync),
    ) -> Result<Self, ClipError> {
        let objects = objects
            .par_iter()
            .map(|object| {
                let (islands, count) = if object.pieces.len() > 1 {
                    let own = outlines
                        .iter()
                        .map(|layer| {
                            (layer.iter())
                                .filter(|area| {
                                    (area.contour.points.first())
                                        .and_then(|point| object_of(*point))
                                        .is_some_and(|frame| object.frame.same_object(&frame))
                                })
                                .collect()
                        })
                        .collect::<Vec<Vec<&ExPolygon>>>();
                    bodies_of(&own)?
                } else {
                    (Vec::new(), 1)
                };
                let several = count > 1;
                // Each shell goes with the body most of it lies on.
                let mut bodies: Vec<Vec<Triangle>> = vec![Vec::new(); count];
                let mut spanned: Vec<Vec<Triangle>> = vec![Vec::new(); count];
                if several {
                    for piece in &object.pieces {
                        if let Some(body) = body_of(piece, &islands, tops, object.frame.origin) {
                            bodies[body].extend(piece);
                        }
                    }
                    for (layer, point, triangles) in &object.spanned {
                        if let Some(body) = body_at(&islands[*layer], *point) {
                            spanned[body].extend(triangles);
                        }
                    }
                }
                let whole = !several || bodies.iter().any(Vec::is_empty);
                let trees = (object.spacings.par_iter())
                    .map(|how| {
                        let tree = |triangles: &[Triangle], spanned: &[Triangle]| {
                            Octree::new(triangles, spanned, how.lines, how.overhangs_only)
                        };
                        let own = if several {
                            (bodies.par_iter().zip(&spanned))
                                .map(|(body, spanned)| {
                                    (!body.is_empty()).then(|| tree(body, spanned))
                                })
                                .collect()
                        } else {
                            Vec::new()
                        };
                        let whole = whole.then(|| {
                            let spanned: Vec<Triangle> = (object.spanned.iter())
                                .flat_map(|(_, _, triangles)| triangles.iter().copied())
                                .collect();
                            tree(&object.pieces.concat(), &spanned)
                        });
                        (*how, own, whole)
                    })
                    .collect();
                Ok(ObjectTrees {
                    frame: object.frame,
                    islands: if several { islands } else { Vec::new() },
                    trees,
                })
            })
            .collect::<Result<_, ClipError>>()?;
        Ok(Octrees { objects })
    }
}

/// The bodies an object's layers are cut from and how many: outlines that
/// lie over one another from layer to layer are of one body.
fn bodies_of(layers: &[Vec<&ExPolygon>]) -> Result<(Islands, usize), ClipError> {
    let mut starts = vec![0];
    for layer in layers {
        starts.push(starts[starts.len() - 1] + layer.len());
    }
    let mut with: Vec<usize> = (0..starts[layers.len()]).collect();
    fn root(with: &mut [usize], mut at: usize) -> usize {
        while with[at] != at {
            with[at] = with[with[at]];
            at = with[at];
        }
        at
    }
    let bounds = |area: &ExPolygon| {
        let points = &area.contour.points;
        points.iter().fold(
            (Coord::MAX, Coord::MAX, Coord::MIN, Coord::MIN),
            |(x0, y0, x1, y1), p| (x0.min(p.x), y0.min(p.y), x1.max(p.x), y1.max(p.y)),
        )
    };
    let boxes: Vec<Vec<_>> = layers
        .iter()
        .map(|layer| layer.iter().map(|area| bounds(area)).collect())
        .collect();
    for at in 1..layers.len() {
        for (a, one) in layers[at - 1].iter().enumerate() {
            for (b, other) in layers[at].iter().enumerate() {
                let (p, q) = (boxes[at - 1][a], boxes[at][b]);
                if p.0 > q.2 || q.0 > p.2 || p.1 > q.3 || q.1 > p.3 {
                    continue;
                }
                let (one_root, other_root) = (
                    root(&mut with, starts[at - 1] + a),
                    root(&mut with, starts[at] + b),
                );
                if one_root != other_root
                    && !edge_clip::intersection(
                        std::slice::from_ref(*one),
                        std::slice::from_ref(*other),
                    )?
                    .is_empty()
                {
                    with[one_root] = other_root;
                }
            }
        }
    }
    // Numbered by their first outline.
    let mut numbers = vec![None; with.len()];
    let mut count = 0;
    let islands = layers
        .iter()
        .enumerate()
        .map(|(at, layer)| {
            layer
                .iter()
                .enumerate()
                .map(|(a, area)| {
                    let root = root(&mut with, starts[at] + a);
                    let body = *numbers[root].get_or_insert_with(|| {
                        count += 1;
                        count - 1
                    });
                    ((*area).clone(), body)
                })
                .collect()
        })
        .collect();
    Ok((islands, count))
}

/// The body whose outline a point lies in, or lies nearest to within a
/// millimetre (PrintObject.cpp `separated_body_at`).
fn body_at(islands: &[(ExPolygon, usize)], point: Point2) -> Option<usize> {
    let mut best = (UNITS_PER_MM, None);
    for (area, body) in islands {
        if crate::fill::expolygon_contains(area, point) {
            return Some(*body);
        }
        for ring in std::iter::once(&area.contour).chain(&area.holes) {
            let points = &ring.points;
            for (at, a) in points.iter().enumerate() {
                let away = crate::hooks::from_segment((*a, points[(at + 1) % points.len()]), point);
                if away.sqrt() < best.0 {
                    best = (away.sqrt(), Some(*body));
                }
            }
        }
    }
    best.1
}

/// The body a shell is of: that on which most of a few of its triangles
/// lie, each looked for a little inside the part (`split_mesh_by_body`).
fn body_of(piece: &[Triangle], islands: &Islands, tops: &[f64], origin: Point2) -> Option<usize> {
    let mut votes: Vec<(usize, usize)> = Vec::new();
    for [a, b, c] in piece.iter().step_by((piece.len() / 8).max(1)) {
        let normal = cross(sub(*b, *a), sub(*c, *a));
        let length = dot(normal, normal).sqrt();
        let inset = if length > 0.0 { INSET / length } else { 0.0 };
        let at = [0, 1, 2].map(|k| (a[k] + b[k] + c[k]) / 3.0 - normal[k] * inset);
        let layer = tops.partition_point(|top| *top < at[2]);
        let Some(islands) = islands.get(layer.min(islands.len().saturating_sub(1))) else {
            continue;
        };
        let point = Point2 {
            x: origin.x + (at[0] * UNITS_PER_MM) as Coord,
            y: origin.y + (at[1] * UNITS_PER_MM) as Coord,
        };
        if let Some(body) = body_at(islands, point) {
            match votes.iter_mut().find(|(of, _)| *of == body) {
                Some(found) => found.1 += 1,
                None => votes.push((body, 1)),
            }
        }
    }
    // The first of those with most.
    votes.sort_by_key(|(body, count)| (std::cmp::Reverse(*count), *body));
    votes.first().map(|(body, _)| *body)
}

/// The octree pattern one layer of a region is filled with.
#[derive(Clone, Debug)]
pub struct OctreeLayer {
    pub trees: Arc<Octrees>,
    pub spacing: OctreeSpacing,
    pub layer: usize,
    /// The top of the layer over the object's foot, in mm.
    pub z: f64,
}

/// Alike when filled from the same trees in the same way.
impl PartialEq for OctreeLayer {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.trees, &other.trees)
            && (self.spacing, self.layer) == (other.spacing, other.layer)
            && self.z == other.z
    }
}

impl OctreeLayer {
    /// The pattern's lines in a surface of the object `frame` is of, from
    /// the frame's origin; `point` is one of the surface's, on the plate.
    pub(crate) fn lines(&self, frame: &Frame, point: Point2) -> Vec<(Point2, Point2)> {
        let objects = &self.trees.objects;
        let Some(object) = (objects.iter())
            .find(|object| object.frame.same_object(frame))
            .or(objects.first())
        else {
            return Vec::new();
        };
        let Some((_, bodies, whole)) =
            (object.trees.iter()).find(|(spacing, _, _)| *spacing == self.spacing)
        else {
            return Vec::new();
        };
        let own = (object.islands.get(self.layer))
            .and_then(|islands| body_at(islands, point))
            .and_then(|body| bodies.get(body)?.as_ref());
        let Some(tree) = own.or(whole.as_ref()).or(bodies.iter().flatten().next()) else {
            return Vec::new();
        };
        tree.lines(self.z)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A box from `low` to `high`, its sides facing out.
    fn block(low: V3, high: V3) -> Vec<Triangle> {
        let at = |c: usize| [0, 1, 2].map(|k| if c >> k & 1 == 1 { high[k] } else { low[k] });
        [
            [0, 2, 3, 1],
            [4, 5, 7, 6],
            [0, 1, 5, 4],
            [2, 6, 7, 3],
            [0, 4, 6, 2],
            [1, 3, 7, 5],
        ]
        .iter()
        .flat_map(|&[a, b, c, d]| [[at(a), at(b), at(c)], [at(a), at(c), at(d)]])
        .collect()
    }

    fn mm(units: i64) -> f64 {
        units as f64 / 1e6
    }

    fn length(lines: &[(Point2, Point2)]) -> f64 {
        (lines.iter())
            .map(|(a, b)| mm(b.x - a.x).hypot(mm(b.y - a.y)))
            .sum()
    }

    /// Where the lines along x lie, in mm, to the few hundredths of a
    /// micrometre the corners' single precision leaves.
    fn levels(tree: &Octree, z: f64) -> Vec<f64> {
        let mut at: Vec<f64> = (tree.lines(z).iter())
            .filter(|(a, b)| (a.y - b.y).abs() < 500 && (a.x - b.x).abs() > 500)
            .map(|(a, _)| mm(a.y))
            .collect();
        at.sort_by(f64::total_cmp);
        at.dedup_by(|a, b| (*a - *b).abs() < 1e-3);
        at
    }

    /// The cubes stand on a corner, so walls `spacing` apart lean from the
    /// upright by the angle whose sine is 1 / √3: a layer cuts them
    /// `spacing` · √1.5 apart, and they move by 1 / √2 of what the layer
    /// rises.
    #[test]
    fn the_lines_are_cubes_standing_on_a_corner() {
        let part = block([-10.0, -10.0, 0.0], [10.0, 10.0, 4.0]);
        let tree = Octree::new(&part, &[], 3.0, false);
        let (lower, upper) = (levels(&tree, 2.0), levels(&tree, 2.2));
        let gap = 3.0 * 1.5f64.sqrt();
        let near = |from: &[f64], to: f64| from.iter().any(|y| (y - to).abs() < 1e-3);
        let inside: Vec<f64> = (lower.iter().copied()).filter(|y| y.abs() < 6.0).collect();
        assert!(inside.len() >= 3, "{lower:?}");
        for y in inside {
            assert!(near(&lower, y + gap) || near(&lower, y - gap), "{lower:?}");
            let by = 0.2 / 2f64.sqrt();
            assert!(
                near(&upper, y + by) || near(&upper, y - by),
                "{y} {upper:?}"
            );
        }
        // The lines run three ways, as much one way as another.
        let lines = tree.lines(2.0);
        for (a, b) in &lines {
            let way = mm(b.y - a.y).atan2(mm(b.x - a.x)).to_degrees();
            assert!((way / 60.0 - (way / 60.0).round()).abs() < 1e-3, "{way}");
        }
    }

    /// Support cubic is as dense as adaptive cubic below a top and sparser
    /// elsewhere; both are sparse deep within a part.
    #[test]
    fn cubes_are_small_only_at_what_counts() {
        let part = block([-20.0, -20.0, 0.0], [20.0, 20.0, 40.0]);
        let adaptive = Octree::new(&part, &[], 1.0, false);
        let support = Octree::new(&part, &[], 1.0, true);
        let at = |tree: &Octree, z: f64| length(&tree.lines(z));
        assert!(at(&adaptive, 39.8) > 1.3 * at(&adaptive, 20.0));
        assert!(at(&support, 39.8) > 0.9 * at(&adaptive, 39.8));
        assert!(at(&support, 20.0) < 0.5 * at(&adaptive, 20.0));
        assert!(at(&support, 0.2) < 0.3 * at(&adaptive, 0.2));
        // A bridge over sparse fill halfway up wants lines beneath it.
        let bridge = [[[-15.0, -15.0, 20.0], [15.0, -15.0, 20.0], [0.0, 15.0, 20.0]]];
        let spanned = Octree::new(&part, &bridge, 1.0, true);
        assert!(at(&spanned, 19.8) > 2.0 * at(&support, 19.8));
        assert!(at(&spanned, 0.2) < 0.5 * at(&spanned, 19.8));
    }

    /// How much some flat triangles cover, in mm².
    fn covered(triangles: &[Triangle]) -> f64 {
        (triangles.iter())
            .map(|[a, b, c]| {
                0.5 * ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])).abs()
            })
            .sum()
    }

    fn ring(points: &[(f64, f64)]) -> edge_geom::Polygon {
        edge_geom::Polygon {
            points: (points.iter())
                .map(|(x, y)| Point2::from_mm(*x, *y))
                .collect(),
        }
    }

    #[test]
    fn triangles_cover_an_area_but_for_its_holes() {
        let area = ExPolygon {
            contour: ring(&[
                (10.0, 10.0),
                (30.0, 10.0),
                (30.0, 20.0),
                (20.0, 14.0),
                (10.0, 20.0),
            ]),
            holes: vec![ring(&[
                (12.0, 11.0),
                (12.0, 13.0),
                (15.0, 13.0),
                (15.0, 11.0),
            ])],
        };
        let triangles = flat_triangles(&area, Point2::from_mm(10.0, 10.0), 3.0);
        assert!((covered(&triangles) - (200.0 - 60.0 - 6.0)).abs() < 1e-9);
        for [x, y, z] in triangles.iter().flatten() {
            assert!((0.0..=20.0).contains(x) && (0.0..=10.0).contains(y) && *z == 3.0);
        }
        // None has its middle in the hole.
        for [a, b, c] in &triangles {
            let [x, y] = [0, 1].map(|k| (a[k] + b[k] + c[k]) / 3.0);
            assert!(
                !((2.0..5.0).contains(&x) && (1.0..3.0).contains(&y)),
                "{x} {y}"
            );
        }
    }

    /// One end of a 3DBenchy's bridge with one wall: the sliver's first side
    /// crosses its last by a fifth of a nanometre. Ear cutting
    /// (`edge_mesh::earcut`) refuses it.
    #[test]
    fn an_outline_that_crosses_itself_by_a_hair_is_covered() {
        let area = ExPolygon {
            contour: ring(&[
                (1.80535, -8.899676),
                (1.803528, -8.91422),
                (0.97912, -8.830169),
                (0.979121, -8.830169),
                (1.953656, -8.929526),
                (2.943077, -9.00132),
                (9.334422, -9.360158),
                (9.385397, -9.311945),
                (9.387639, 0.0),
                (1.80535, 0.0),
            ]),
            holes: Vec::new(),
        };
        let triangles = flat_triangles(&area, Point2 { x: 0, y: 0 }, 0.0);
        let whole: f64 = {
            let points = &area.contour.points;
            (0..points.len())
                .map(|at| (points[at], points[(at + 1) % points.len()]))
                .map(|(a, b)| 0.5 * (a.x as f64 * b.y as f64 - b.x as f64 * a.y as f64))
                .sum::<f64>()
                / (UNITS_PER_MM * UNITS_PER_MM)
        };
        assert!(whole > 60.0 && (covered(&triangles) - whole).abs() < 1e-4);
    }

    #[test]
    fn a_triangle_through_a_box_with_no_corner_in_it_meets_it() {
        let cube = ([0.0; 3], [1.0; 3]);
        let across = [[-9.0, -9.0, 0.5], [9.0, -9.0, 0.5], [0.0, 9.0, 0.5]];
        assert!(meets(&across, cube));
        assert!(!meets(&across.map(|[x, y, z]| [x, y, z + 1.0]), cube));
        // Past an edge: within the box's reach on every axis, and clear.
        let past = [[1.9, 0.0, 0.0], [0.0, 1.9, 2.0], [1.9, 1.9, 1.0]];
        assert!(meets(
            &[[0.9, 0.0, 0.0], [0.0, 0.9, 1.0], [0.9, 0.9, 0.5]],
            cube
        ));
        assert!(!meets(&past.map(|[x, y, z]| [x + 0.6, y + 0.6, z]), cube));
    }

    /// Two bodies of one object that never touch each have a tree about
    /// their own middle (PrintObject.cpp `prepare_adaptive_infill_data`),
    /// and each region the lines of its own density.
    #[test]
    fn bodies_and_regions_have_trees_of_their_own() {
        let square = |x: f64| ExPolygon {
            contour: edge_geom::Polygon {
                points: [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)]
                    .map(|(dx, dy)| Point2::from_mm(x + dx, dy))
                    .to_vec(),
            },
            holes: Vec::new(),
        };
        let layers: Vec<Vec<ExPolygon>> = (0..20)
            .map(|layer| match layer {
                0..10 => vec![square(0.0), square(17.0)],
                _ => vec![square(0.0)],
            })
            .collect();
        let outlines: Vec<&[ExPolygon]> = layers.iter().map(Vec::as_slice).collect();
        let tops: Vec<f64> = (1..=20).map(|layer| 0.2 * f64::from(layer)).collect();
        let tall = block([0.0; 3], [10.0, 10.0, 4.0]);
        let low = block([17.0, 0.0, 0.0], [27.0, 10.0, 2.0]);
        let frame = Frame {
            origin: Point2 { x: 0, y: 0 },
            bounds: None,
            turned: 0.0,
            body: None,
        };
        let how = |lines: f64| OctreeSpacing {
            lines,
            overhangs_only: false,
        };
        let object = OctreeObject {
            frame,
            pieces: vec![tall.clone(), low.clone()],
            spanned: Vec::new(),
            spacings: vec![how(2.0), how(1.0)],
        };
        // The object is known by where it stands, whatever else is said of
        // it for a surface; another stands before it.
        let seen = Frame {
            turned: 0.5,
            body: Some((Point2::from_mm(17.0, 0.0), Point2::from_mm(27.0, 10.0))),
            ..frame
        };
        let other = OctreeObject {
            frame: Frame {
                origin: Point2::from_mm(90.0, 0.0),
                ..frame
            },
            pieces: vec![block([0.0; 3], [40.0, 40.0, 40.0])],
            spanned: Vec::new(),
            spacings: vec![how(2.0), how(1.0)],
        };
        let trees =
            Arc::new(Octrees::build(&[other, object], &outlines, &tops, &|_| Some(seen)).unwrap());
        for (part, x) in [(&tall, 5.0), (&low, 22.0)] {
            for lines in [2.0, 1.0] {
                let layer = OctreeLayer {
                    trees: Arc::clone(&trees),
                    spacing: how(lines),
                    layer: 4,
                    z: tops[4],
                };
                assert_eq!(
                    layer.lines(&seen, Point2::from_mm(x, 5.0)),
                    Octree::new(part, &[], lines, false).lines(tops[4]),
                    "{x} {lines}"
                );
            }
        }
    }
}
