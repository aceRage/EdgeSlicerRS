//! Lightning infill (Fill/Lightning): nothing but branches under what
//! would otherwise be laid over air. From the top layer down, points of
//! the sparse fill with none above them that are further than a line's
//! spacing from what holds them are joined to the nearest branch or wall;
//! each layer hands its trees to the one below, a little shorter and a
//! little straighter, until they have drawn back into the walls.

use std::collections::HashMap;

use edge_clip::{ClipError, Join};
use edge_geom::{Coord, ExPolygon, Point2};
use rayon::prelude::*;

use crate::{Frame, Surface, SurfaceKind, WorthBridging};

/// The size of the cells branches and walls are looked up by
/// (`locator_cell_size`): 4 mm.
const CELL: Coord = 4_000_000;

/// How a region's branches grow, in units and as shares of a layer's
/// height.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LightningHow {
    /// How far a branch's tip holds up what is over it.
    pub radius: Coord,
    /// How far out from a wall fill needs no branch, how much of a loose
    /// end is dropped and how far a bend is moved, for a layer 1 high: the
    /// tangents of `lightning_overhang_angle`, `lightning_prune_angle` and
    /// `lightning_straightening_angle`.
    pub overhang: f64,
    pub prune: f64,
    pub straighten: f64,
}

/// What an object's trees grow in.
pub struct LightningObject {
    /// The object as its surfaces know it.
    pub frame: Frame,
    /// Its sparse fill, layer by layer ([`sparse_under_bridges`]).
    pub sparse: Vec<Vec<ExPolygon>>,
    /// The height of each layer, in mm.
    pub heights: Vec<f64>,
    /// How its regions grow theirs.
    pub hows: Vec<LightningHow>,
}

type Paths = Vec<Vec<Point2>>;

/// The branches of all objects on a plate, for
/// [`crate::FillParams::lightning`].
#[derive(Debug, Default)]
pub struct Lightning {
    /// By object and by how they grow: each layer's branches, from the
    /// object's middle, each path ending at the junction or wall it grows
    /// from.
    grown: Vec<(Frame, LightningHow, Vec<Paths>)>,
}

impl Lightning {
    pub fn grow(objects: &[LightningObject]) -> Result<Self, ClipError> {
        let jobs: Vec<(&LightningObject, LightningHow)> = (objects.iter())
            .flat_map(|object| object.hows.iter().map(move |how| (object, *how)))
            .collect();
        let grown = jobs
            .into_par_iter()
            .map(|(object, how)| Ok((object.frame, how, trees(object, how)?)))
            .collect::<Result<_, ClipError>>()?;
        Ok(Lightning { grown })
    }
}

/// The branches one region's fill is laid from.
#[derive(Clone, Debug)]
pub struct LightningLayer {
    pub trees: std::sync::Arc<Lightning>,
    pub how: LightningHow,
    /// The layer, counted from the object's own first.
    pub layer: usize,
}

impl PartialEq for LightningLayer {
    fn eq(&self, other: &Self) -> bool {
        std::sync::Arc::ptr_eq(&self.trees, &other.trees)
            && (self.how, self.layer) == (other.how, other.layer)
    }
}

impl LightningLayer {
    /// The layer's branches from the middle of the object `frame` is of,
    /// each stopping `short` of the junction or wall it grows from
    /// (`Layer::convertToLines`).
    pub(crate) fn lines(&self, frame: &Frame, short: Coord) -> Paths {
        let grown = (self.trees.grown.iter())
            .find(|(object, how, _)| object.same_object(frame) && *how == self.how);
        let Some(layer) = grown.and_then(|(_, _, layers)| layers.get(self.layer)) else {
            return Vec::new();
        };
        let mut paths = layer.clone();
        let mut at = 0;
        while at < paths.len() {
            if shorten(&mut paths[at], short) {
                at += 1;
            } else {
                paths.swap_remove(at);
            }
        }
        paths
    }
}

/// Takes `short` off a path's end; false where nothing is left of it
/// (`Node::removeJunctionOverlap`).
fn shorten(path: &mut Vec<Point2>, mut short: Coord) -> bool {
    while let [.., before, last] = path[..] {
        let length = distance(before, last);
        if length >= short {
            let share = short as f64 / length as f64;
            *path.last_mut().expect("two points") = Point2 {
                x: last.x + ((before.x - last.x) as f64 * share) as Coord,
                y: last.y + ((before.y - last.y) as f64 * share) as Coord,
            };
            return true;
        }
        short -= length;
        path.pop();
    }
    false
}

/// An object's sparse fill as its branches should see it, layer by layer:
/// `surfaces` by region and layer of which `own` picks the object's. What
/// is `worth` bridging over sparse fill that `lightning` regions lay is
/// taken for solid 3 mm further round, so that branches also grow under
/// the ends of the bridge's lines (PrintObject.cpp `bridge_over_infill`,
/// "LIGHTNING INFILL SECTION").
///
/// The reference stops at the first region of a layer that has no sparse
/// fill, and leaves out those after it.
pub fn sparse_under_bridges(
    surfaces: &[Vec<Vec<Surface>>],
    lightning: &[bool],
    worth: &WorthBridging,
    own: &(dyn Fn(&ExPolygon) -> bool + Sync),
) -> Result<Vec<Vec<ExPolygon>>, ClipError> {
    let count = surfaces.first().map_or(0, Vec::len);
    let of_kind = |region: usize, layer: usize, kind: SurfaceKind| -> Vec<ExPolygon> {
        (surfaces[region][layer].iter())
            .filter(|surface| surface.kind == kind && own(&surface.area))
            .map(|surface| surface.area.clone())
            .collect()
    };
    // Each layer's by region: as it is, and with its bridges grown.
    let layers: Vec<(Paths2, Option<Paths2>)> = (0..count)
        .into_par_iter()
        .map(|layer| {
            let plain: Paths2 = (0..surfaces.len())
                .map(|region| of_kind(region, layer, SurfaceKind::Sparse))
                .collect();
            let bridges: Vec<(usize, &[ExPolygon])> = worth
                .areas(surfaces, layer)
                .filter(|(_, whole, _)| own(whole))
                .map(|(region, _, area)| (region, area))
                .collect();
            if bridges.is_empty() {
                return Ok((plain, None));
            }
            let grown = (plain.iter().enumerate())
                .map(|(region, sparse)| {
                    let mut solid = of_kind(region, layer, SurfaceKind::InternalSolid);
                    for (_, area) in bridges.iter().filter(|(of, _)| *of == region) {
                        let wider = edge_clip::offset(area, edge_geom::scaled(3.0), Join::MITER)?;
                        solid.extend(edge_clip::intersection(sparse, &wider)?);
                    }
                    edge_clip::difference(sparse, &solid)
                })
                .collect::<Result<_, ClipError>>()?;
            Ok((plain, Some(grown)))
        })
        .collect::<Result<_, ClipError>>()?;
    // Bottom up, for whether a layer is grown hangs on what is left of the
    // one below it.
    let branches_in = |areas: &Paths2| {
        (areas.iter().zip(lightning)).any(|(sparse, branches)| *branches && !sparse.is_empty())
    };
    let mut below = false;
    let mut out = Vec::with_capacity(count);
    for (plain, grown) in layers {
        let areas = grown.filter(|_| below).unwrap_or(plain);
        below = branches_in(&areas);
        out.push(areas.into_iter().flatten().collect());
    }
    // Where two of them touch there is no wall to grow from. (The
    // reference takes each area's edge for one.)
    (out.into_par_iter())
        .map(|areas: Vec<ExPolygon>| {
            if areas.len() > 1 {
                edge_clip::closing(&areas, SNAP, Join::MITER)
            } else {
                Ok(areas)
            }
        })
        .collect()
}

/// Edges meant to coincide are made to (`SCALED_EPSILON`).
const SNAP: Coord = 100;

/// A branch stands on a wall it is no further from than this, as its place
/// is in whole units.
const ON: f64 = 2.0;

/// Areas by region.
type Paths2 = Vec<Vec<ExPolygon>>;

/// The whole units between two points.
fn distance(a: Point2, b: Point2) -> Coord {
    ((a.x - b.x) as f64).hypot((a.y - b.y) as f64) as Coord
}

fn squared(a: Point2, b: Point2) -> i64 {
    let (x, y) = (a.x - b.x, a.y - b.y);
    x * x + y * y
}

/// The point of the segment `a` to `b` nearest to `p`, and the square of
/// how far off it is (`line_alg::distance_to_squared`).
fn nearest_on(a: Point2, b: Point2, p: Point2) -> (Point2, f64) {
    let v = ((b.x - a.x) as f64, (b.y - a.y) as f64);
    let to = ((p.x - a.x) as f64, (p.y - a.y) as f64);
    let length = v.0 * v.0 + v.1 * v.1;
    let along = if length == 0.0 {
        0.0
    } else {
        (to.0 * v.0 + to.1 * v.1) / length
    };
    let off = |q: Point2| {
        let (x, y) = ((p.x - q.x) as f64, (p.y - q.y) as f64);
        x * x + y * y
    };
    if along <= 0.0 {
        (a, off(a))
    } else if along >= 1.0 {
        (b, off(b))
    } else {
        let (x, y) = (along * v.0 - to.0, along * v.1 - to.1);
        let at = Point2 {
            x: (a.x as f64 + along * v.0) as Coord,
            y: (a.y as f64 + along * v.1) as Coord,
        };
        (at, x * x + y * y)
    }
}

/// A layer's sparse fill, its edges to be looked up by where they lie.
struct Outlines {
    rings: Vec<Vec<Point2>>,
    low: Point2,
    cols: Coord,
    rows: Coord,
    cells: Vec<Vec<(Point2, Point2)>>,
}

impl Outlines {
    /// Of areas about `middle`.
    fn new(areas: &[ExPolygon], middle: Point2) -> Self {
        let rings: Vec<Vec<Point2>> = (areas.iter())
            .flat_map(ExPolygon::rings)
            .filter(|ring| ring.points.len() > 2)
            .map(|ring| {
                (ring.points.iter())
                    .map(|p| Point2 {
                        x: p.x - middle.x,
                        y: p.y - middle.y,
                    })
                    .collect()
            })
            .collect();
        let (low, high) = bounds(rings.iter().flatten().copied()).unwrap_or_default();
        let (cols, rows) = ((high.x - low.x) / CELL + 1, (high.y - low.y) / CELL + 1);
        let mut found = Outlines {
            rings,
            low,
            cols,
            rows,
            cells: vec![Vec::new(); (cols * rows) as usize],
        };
        let mut edges = Vec::new();
        for ring in &found.rings {
            let mut from = ring[ring.len() - 1];
            for &to in ring {
                edges.push((from, to));
                from = to;
            }
        }
        for edge in edges {
            for cell in found.along(edge.0, edge.1) {
                found.cells[cell].push(edge);
            }
        }
        found
    }

    /// The cells a segment passes through or close by.
    fn along(&self, a: Point2, b: Point2) -> Vec<usize> {
        const SPARE: f64 = 16.0;
        let place = |v: f64, low: Coord, cells: Coord| {
            (((v - low as f64) / CELL as f64).floor() as Coord).clamp(0, cells - 1)
        };
        let (a, b) = if a.y <= b.y { (a, b) } else { (b, a) };
        let (ax, ay, bx, by) = (a.x as f64, a.y as f64, b.x as f64, b.y as f64);
        let (from, to) = (
            place(ay - SPARE, self.low.y, self.rows),
            place(by + SPARE, self.low.y, self.rows),
        );
        let x_at = |y: f64| ax + ((y - ay) / (by - ay)).clamp(0.0, 1.0) * (bx - ax);
        let mut cells = Vec::new();
        for row in from..=to {
            let bottom = (self.low.y + row * CELL) as f64;
            let enters = if row == from {
                ax
            } else {
                x_at(bottom - SPARE)
            };
            let leaves = if row == to {
                bx
            } else {
                x_at(bottom + CELL as f64 + SPARE)
            };
            let first = place(enters.min(leaves) - SPARE, self.low.x, self.cols);
            let last = place(enters.max(leaves) + SPARE, self.low.x, self.cols);
            cells.extend((first..=last).map(|col| (row * self.cols + col) as usize));
        }
        cells
    }

    /// Whether an edge lies across the way from `a` to `b`, or touches it.
    fn between(&self, a: Point2, b: Point2) -> bool {
        (self.along(a, b).into_iter())
            .any(|cell| self.cells[cell].iter().any(|edge| meet(*edge, (a, b))))
    }

    /// Where the way from `a` to `b` last crosses an edge, if that is
    /// within `reach` of `b` (`lineSegmentPolygonsIntersection`).
    ///
    /// The reference measures how far the first crossing it finds is from
    /// `b` before it has put it down, so that it is off by whatever was in
    /// memory and most crossings are missed.
    fn crossed(&self, a: Point2, b: Point2, reach: Coord) -> Option<Point2> {
        let mut nearest: Option<((f64, f64), f64)> = None;
        for cell in self.along(a, b) {
            for &edge in &self.cells[cell] {
                if let Some(at) = crossing(edge, (a, b)) {
                    let (x, y) = (at.0 - b.x as f64, at.1 - b.y as f64);
                    let off = x * x + y * y;
                    if nearest.is_none_or(|(_, least)| off < least) {
                        nearest = Some((at, off));
                    }
                }
            }
        }
        nearest
            .filter(|(_, off)| *off < reach as f64 * reach as f64)
            .map(|((x, y), _)| Point2 {
                x: x as Coord,
                y: y as Coord,
            })
    }

    /// Whether an edge lies between `a` and `b`, within `reach` of `b`. The
    /// wall `b` itself stands on does not.
    ///
    /// The reference asks where two lines cross with their ends given for
    /// their directions, and of a function with a sign the wrong way round
    /// (`Geometry::segment_segment_intersection`), so it finds such a wall
    /// where there is none and hardly ever one that is there.
    fn parts(&self, a: Point2, b: Point2, reach: Coord) -> bool {
        (self.along(a, b).into_iter())
            .flat_map(|cell| &self.cells[cell])
            .filter_map(|&edge| crossing(edge, (a, b)))
            .map(|(x, y)| (x - b.x as f64).hypot(y - b.y as f64))
            .any(|off| off > ON && off < reach as f64)
    }

    /// Whether a point lies within, its edges included.
    fn holds(&self, p: Point2) -> bool {
        let mut inside = false;
        for ring in &self.rings {
            let mut a = ring[ring.len() - 1];
            for &b in ring {
                let side = (b.x - a.x) as i128 * (p.y - a.y) as i128
                    - (b.y - a.y) as i128 * (p.x - a.x) as i128;
                if side == 0
                    && (a.x.min(b.x)..=a.x.max(b.x)).contains(&p.x)
                    && (a.y.min(b.y)..=a.y.max(b.y)).contains(&p.y)
                {
                    return true;
                }
                if (a.y > p.y) != (b.y > p.y) && (side > 0) == (b.y > a.y) {
                    inside = !inside;
                }
                a = b;
            }
        }
        inside
    }

    /// The point of the edges nearest to `p`.
    fn nearest(&self, p: Point2) -> Option<Point2> {
        let mut best: Option<(Point2, f64)> = None;
        for ring in &self.rings {
            let mut a = ring[ring.len() - 1];
            for &b in ring {
                let (at, off) = nearest_on(a, b, p);
                if best.is_none_or(|(_, least)| off < least) {
                    best = Some((at, off));
                }
                a = b;
            }
        }
        best.map(|(at, _)| at)
    }
}

fn bounds(points: impl Iterator<Item = Point2>) -> Option<(Point2, Point2)> {
    points.fold(None, |found, p| {
        let (low, high) = found.unwrap_or((p, p));
        Some((
            Point2 {
                x: low.x.min(p.x),
                y: low.y.min(p.y),
            },
            Point2 {
                x: high.x.max(p.x),
                y: high.y.max(p.y),
            },
        ))
    })
}

/// Whether two segments have a point in common that is not an end of both
/// (`Geometry::segments_intersect`).
fn meet((a, b): (Point2, Point2), (c, d): (Point2, Point2)) -> bool {
    let side = |p: Point2, q: Point2, r: Point2| {
        ((q.x - p.x) as i128 * (r.y - p.y) as i128 - (q.y - p.y) as i128 * (r.x - p.x) as i128)
            .signum()
    };
    let one = side(a, b, c) * side(a, b, d);
    let other = side(c, d, a) * side(c, d, b);
    if one > 0 || other > 0 {
        return false;
    }
    if one != 0 || other != 0 {
        return true;
    }
    if side(a, b, c) != 0 || side(a, b, d) != 0 {
        // An end of one is an end of the other: a branch may join another
        // that stands in a corner of the wall.
        return false;
    }
    // On one line: they meet where they overlap.
    let reach =
        |p: Coord, q: Coord, r: Coord, s: Coord| p.min(q) <= r.max(s) && r.min(s) <= p.max(q);
    reach(a.x, b.x, c.x, d.x) && reach(a.y, b.y, c.y, d.y)
}

/// The point two segments cross in, if they do and are not parallel.
fn crossing((a, b): (Point2, Point2), (c, d): (Point2, Point2)) -> Option<(f64, f64)> {
    let v = ((b.x - a.x) as f64, (b.y - a.y) as f64);
    let w = ((d.x - c.x) as f64, (d.y - c.y) as f64);
    let across = v.0 * w.1 - v.1 * w.0;
    if across.abs() < 1e-4 {
        return None;
    }
    let from = ((c.x - a.x) as f64, (c.y - a.y) as f64);
    let t = (from.0 * w.1 - from.1 * w.0) / across;
    let u = (from.0 * v.1 - from.1 * v.0) / across;
    ((0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u))
        .then_some((a.x as f64 + t * v.0, a.y as f64 + t * v.1))
}

/// A point of a tree, its neighbours by number.
#[derive(Clone, Debug)]
struct Node {
    at: Point2,
    /// None for a root.
    parent: Option<usize>,
    children: Vec<usize>,
    /// Of a root: where it last stood on a wall.
    stood: Option<Point2>,
}

/// The trees of one layer.
#[derive(Default)]
struct Forest {
    nodes: Vec<Node>,
    roots: Vec<usize>,
}

/// A layer's nodes by the cell they lie in, counted from `low`.
struct Nearby {
    low: Point2,
    cells: HashMap<(Coord, Coord), Vec<usize>>,
}

impl Nearby {
    fn cell(&self, p: Point2) -> (Coord, Coord) {
        ((p.x - self.low.x) / CELL, (p.y - self.low.y) / CELL)
    }

    fn insert(&mut self, node: usize, at: Point2) {
        let cell = self.cell(at);
        self.cells.entry(cell).or_default().push(node);
    }
}

/// What a branch is to grow from (`GroundingLocation`).
enum Ground {
    Wall(Point2),
    Branch(usize),
}

impl Forest {
    fn add(&mut self, at: Point2, stood: Option<Point2>) -> usize {
        self.nodes.push(Node {
            at,
            parent: None,
            children: Vec::new(),
            stood,
        });
        self.nodes.len() - 1
    }

    fn hang(&mut self, child: usize, on: usize) {
        self.nodes[on].children.push(child);
        self.nodes[child].parent = Some(on);
    }

    /// A tree's nodes, each before its children, in their order.
    fn nodes_of(&self, tree: usize) -> Vec<usize> {
        let mut found = Vec::new();
        let mut open = vec![tree];
        while let Some(node) = open.pop() {
            found.push(node);
            open.extend(self.nodes[node].children.iter().rev());
        }
        found
    }

    fn nearby(&self, low: Point2) -> Nearby {
        let mut found = Nearby {
            low,
            cells: HashMap::new(),
        };
        for &tree in &self.roots {
            for node in self.nodes_of(tree) {
                found.insert(node, self.nodes[node].at);
            }
        }
        found
    }

    /// Makes `node` the root of its tree, the way to the old one turned
    /// about (`Node::reroot`).
    fn reroot(&mut self, node: usize) {
        let mut way = vec![node];
        while let Some(parent) = self.nodes[way[way.len() - 1]].parent {
            way.push(parent);
        }
        for pair in way.windows(2) {
            self.nodes[pair[1]]
                .children
                .retain(|child| *child != pair[0]);
        }
        for pair in way.windows(2) {
            self.nodes[pair[0]].children.push(pair[1]);
            self.nodes[pair[1]].parent = Some(pair[0]);
        }
        self.nodes[node].parent = None;
    }

    /// The node of a tree nearest to a point.
    fn closest(&self, tree: usize, to: Point2) -> usize {
        let mut best = (tree, distance(self.nodes[tree].at, to));
        for node in self.nodes_of(tree) {
            let off = distance(self.nodes[node].at, to);
            if off < best.1 {
                best = (node, off);
            }
        }
        best.0
    }

    /// What to join `point` to (`Layer::getBestGroundingLocation`): the
    /// nearest wall, or a branch that is nearer, or not much further off,
    /// with no wall between, if the wall is not within `beside` anyway.
    /// `but` is a tree not to join it to.
    fn ground(
        &self,
        point: Point2,
        outlines: &Outlines,
        nearby: &Nearby,
        radius: Coord,
        beside: Coord,
        but: Option<usize>,
    ) -> Option<Ground> {
        let wall = outlines.nearest(point)?;
        let mut least = distance(wall, point);
        let mut best = None;
        if least >= beside {
            let reach = least;
            let low = nearby.cell(Point2 {
                x: point.x - reach,
                y: point.y - reach,
            });
            let high = nearby.cell(Point2 {
                x: point.x + reach + CELL,
                y: point.y + reach + CELL,
            });
            for row in low.1..high.1 {
                for col in low.0..high.0 {
                    for &node in nearby.cells.get(&(col, row)).into_iter().flatten() {
                        // What joins fewer than four branches is taken
                        // rather than a new branch grown.
                        let own = &self.nodes[node];
                        let joined = usize::from(own.parent.is_some()) + own.children.len();
                        let gain = if (1..4).contains(&joined) {
                            4 * radius
                        } else {
                            0
                        };
                        let off = distance(own.at, point) - gain;
                        if off < least
                            && !but.is_some_and(|tree| self.grows_from(node, tree))
                            && !outlines.between(point, own.at)
                        {
                            (least, best) = (off, Some(node));
                        }
                    }
                }
            }
        }
        Some(best.map_or(Ground::Wall(wall), Ground::Branch))
    }

    fn grows_from(&self, node: usize, from: usize) -> bool {
        let mut at = Some(node);
        while let Some(here) = at {
            if here == from {
                return true;
            }
            at = self.nodes[here].parent;
        }
        false
    }

    /// Grows a branch to each point of `unheld` in turn that none holds up
    /// yet (`Layer::generateNewTrees`).
    fn grow(&mut self, mut unheld: Unheld, outlines: &Outlines, radius: Coord, beside: Coord) {
        let mut nearby = self.nearby(outlines.low);
        while let Some(point) = unheld.next() {
            let from = match self.ground(point, outlines, &nearby, radius, beside, None) {
                Some(Ground::Wall(wall)) => {
                    let root = self.add(wall, Some(wall));
                    self.roots.push(root);
                    nearby.insert(root, wall);
                    root
                }
                Some(Ground::Branch(branch)) => branch,
                None => return,
            };
            let leaf = self.add(point, None);
            self.hang(leaf, from);
            nearby.insert(leaf, point);
            unheld.hold(point);
        }
    }

    /// Joins the trees handed down from the layer above to this layer's
    /// walls or to one another (`Layer::reconnectRoots`).
    fn reconnect(&mut self, trees: &[usize], outlines: &Outlines, radius: Coord, beside: Coord) {
        /// Trees this much nearer a wall than fill needs a branch are still
        /// joined to branches.
        const LESS: Coord = 100;
        let mut nearby = self.nearby(outlines.low);
        for &tree in trees {
            let place = (self.roots.iter().position(|root| *root == tree))
                .expect("a tree handed down is still one");
            let at = self.nodes[tree].at;
            if let Some(stood) = self.nodes[tree].stood
                && stood != at
                && let Some(wall) = outlines.crossed(at, stood, 2 * CELL)
            {
                let root = self.add(wall, Some(wall));
                self.hang(root, tree);
                self.reroot(root);
                nearby.insert(root, wall);
                self.roots[place] = root;
                continue;
            }
            match self.ground(at, outlines, &nearby, radius, beside - LESS, Some(tree)) {
                Some(Ground::Wall(wall)) if wall != at => {
                    let root = self.add(wall, Some(wall));
                    let nearest = self.closest(tree, wall);
                    self.reroot(nearest);
                    self.hang(nearest, root);
                    nearby.insert(root, wall);
                    self.roots[place] = root;
                }
                Some(Ground::Branch(branch)) => {
                    let nearest = self.closest(tree, self.nodes[branch].at);
                    self.reroot(nearest);
                    self.hang(nearest, branch);
                    self.roots.swap_remove(place);
                }
                _ => {}
            }
        }
    }

    /// The trees as the layer below starts with them, cut at its
    /// `outlines` (`Node::propagateToNextLayer`): loose ends `prune`
    /// shorter, bends moved up to `straighten` towards the straight.
    fn below(&self, outlines: &Outlines, prune: Coord, straighten: Coord) -> Forest {
        let mut below = Forest::default();
        for &tree in &self.roots {
            let copy = self.copy(tree, &mut below);
            below.prune(copy, prune);
            let at = below.nodes[copy].at;
            below.straighten(copy, straighten, at, 0);
            if below.realign(copy, outlines) {
                below.roots.push(copy);
            }
        }
        below
    }

    fn copy(&self, tree: usize, into: &mut Forest) -> usize {
        let own = &self.nodes[tree];
        let first = into.add(own.at, Some(own.stood.unwrap_or(own.at)));
        let mut open: Vec<(usize, usize)> = vec![(tree, first)];
        while let Some((node, copied)) = open.pop() {
            for &child in &self.nodes[node].children {
                let new = into.add(self.nodes[child].at, None);
                into.hang(new, copied);
                open.push((child, new));
            }
        }
        first
    }

    /// Takes `much` off a tree's loose ends; how much came off the longest
    /// way below `node` (`Node::prune`).
    fn prune(&mut self, node: usize, much: Coord) -> Coord {
        if much <= 0 {
            return 0;
        }
        let mut most = 0;
        let mut kept = Vec::new();
        for child in std::mem::take(&mut self.nodes[node].children) {
            let off = self.prune(child, much);
            if off >= much {
                most = most.max(off);
                kept.push(child);
                continue;
            }
            let (a, b) = (self.nodes[node].at, self.nodes[child].at);
            let length = distance(a, b);
            if off + length <= much {
                most = most.max(off + length);
                continue;
            }
            self.nodes[child].at = towards(b, a, (much - off) as f64);
            most = most.max(much);
            kept.push(child);
        }
        self.nodes[node].children = kept;
        most
    }

    /// Moves what lies between one junction and the next towards the
    /// straight way there, and junctions towards the middle of their
    /// neighbours, by at most `by`. `above` is the last junction and
    /// `along` how far from it `node` is by the branch. Gives how long the
    /// branch is to the next, and where that is (`Node::straighten`).
    fn straighten(
        &mut self,
        node: usize,
        by: Coord,
        above: Point2,
        along: Coord,
    ) -> (Coord, Point2) {
        let at = self.nodes[node].at;
        if let [child] = self.nodes[node].children[..] {
            let on = along + distance(at, self.nodes[child].at);
            let (whole, next) = self.straighten(child, by, above, on);
            if above != next {
                let part = |a: Coord, b: Coord| a + (b - a) * along / whole.max(1);
                let straight = Point2 {
                    x: part(above.x, next.x),
                    y: part(above.y, next.y),
                };
                self.nodes[node].at = if squared(straight, at) <= by * by {
                    straight
                } else {
                    towards(at, straight, by as f64)
                };
            }
            // One that lies on the straight between its neighbours goes.
            let child = self.nodes[node].children[0];
            if let Some(parent) = self.nodes[node].parent {
                let (from, to) = (self.nodes[parent].at, self.nodes[child].at);
                if squared(to, from) < (CELL / 2) * (CELL / 2)
                    && nearest_on(from, to, self.nodes[node].at).1 < 100.0
                {
                    self.nodes[child].parent = Some(parent);
                    for sibling in &mut self.nodes[parent].children {
                        if *sibling == node {
                            *sibling = child;
                            break;
                        }
                    }
                }
            }
            return (whole, next);
        }
        const WEIGHT: f64 = 1000.0;
        let pull = |to: Point2| {
            let toward = towards(at, to, WEIGHT);
            Point2 {
                x: toward.x - at.x,
                y: toward.y - at.y,
            }
        };
        let mut way = pull(above);
        // Where a junction is so near that both would move to and fro.
        let mut held = false;
        for index in 0..self.nodes[node].children.len() {
            let child = self.nodes[node].children[index];
            let off = distance(at, self.nodes[child].at);
            let (whole, next) = self.straighten(child, by, at, off);
            let more = pull(next);
            way = Point2 {
                x: way.x + more.x,
                y: way.y + more.y,
            };
            held |= whole < by;
        }
        let own = &mut self.nodes[node];
        if way != Point2::default() && !own.children.is_empty() && own.parent.is_some() && !held {
            let (most, length) = (by * 3 / 4, distance(way, Point2::default()));
            if length > most {
                way = Point2 {
                    x: way.x * most / length,
                    y: way.y * most / length,
                };
            }
            own.at = Point2 {
                x: at.x + way.x,
                y: at.y + way.y,
            };
        }
        (along, own.at)
    }

    /// Cuts a tree at `outlines`: what is outside goes, and what grew
    /// beyond is a tree by itself. Whether `node` stays
    /// (`Node::realign`).
    fn realign(&mut self, node: usize, outlines: &Outlines) -> bool {
        if outlines.rings.is_empty() {
            return false;
        }
        let at = self.nodes[node].at;
        let children = std::mem::take(&mut self.nodes[node].children);
        if !outlines.holds(at) {
            for child in children {
                if self.realign(child, outlines) {
                    self.cut(child, Some(at));
                }
            }
            return false;
        }
        let mut kept = Vec::new();
        for child in children {
            if !self.realign(child, outlines) {
                continue;
            }
            // The wall may lie between them, near this one.
            if outlines.parts(self.nodes[child].at, at, 2 * CELL) {
                self.cut(child, None);
                self.nodes[node].stood = None;
            } else {
                kept.push(child);
            }
        }
        self.nodes[node].children = kept;
        true
    }

    fn cut(&mut self, child: usize, stood: Option<Point2>) {
        self.nodes[child].parent = None;
        self.nodes[child].stood = stood;
        self.roots.push(child);
    }

    /// The branches as paths, each from a tip to the junction it grows
    /// from, one of each junction's going on to the next
    /// (`Node::convertToPolylines`).
    fn paths(&self) -> Paths {
        let mut out = Vec::new();
        for &tree in &self.roots {
            out.push(Vec::new());
            let first = out.len() - 1;
            self.path_of(tree, first, &mut out);
        }
        out
    }

    fn path_of(&self, node: usize, path: usize, out: &mut Paths) {
        let Node { at, children, .. } = &self.nodes[node];
        if children.is_empty() {
            out[path].push(*at);
            return;
        }
        // Which one goes on is as good as chance and hangs on the place
        // alone.
        let mix = (at.x as u64).wrapping_mul(73_856_093) ^ (at.y as u64).wrapping_mul(19_349_663);
        let first = (mix % children.len() as u64) as usize;
        self.path_of(children[first], path, out);
        out[path].push(*at);
        for on in 1..children.len() {
            out.push(Vec::new());
            let own = out.len() - 1;
            self.path_of(children[(first + on) % children.len()], own, out);
            out[own].push(*at);
        }
    }
}

/// `by` units from `a` the way to `b`; `a` itself where they are one.
fn towards(a: Point2, b: Point2, by: f64) -> Point2 {
    let (x, y) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
    let length = x.hypot(y);
    if length == 0.0 {
        return a;
    }
    Point2 {
        x: a.x + (x / length * by) as Coord,
        y: a.y + (y / length * by) as Coord,
    }
}

/// The points of a layer that want holding up, in the order they are to be
/// seen to (`DistanceField`).
struct Unheld {
    points: Vec<(Point2, Coord)>,
    held: Vec<bool>,
    next: usize,
    radius: Coord,
    cell: Coord,
    low: Point2,
    at: HashMap<(Coord, Coord), usize>,
}

impl Unheld {
    /// Points a sixth of `radius` apart over `overhang`, which is about
    /// `middle`.
    fn new(
        overhang: &[ExPolygon],
        middle: Point2,
        radius: Coord,
        low: Point2,
    ) -> Result<Self, ClipError> {
        let cell = (radius / 6).max(1);
        let mut points: Vec<(Point2, Coord)> = Vec::new();
        let all = bounds((overhang.iter()).flat_map(|area| area.contour.points.iter().copied()));
        if let Some((from, to)) = all {
            // Threads too thin to hold a point go.
            let open = edge_clip::offset2(overhang, -cell / 2, cell / 2, Join::MITER)?;
            let columns = ((to.x - from.x + cell - 1) / cell) as usize;
            for area in &open {
                let rings: Vec<Vec<Point2>> = (area.rings())
                    .map(|ring| {
                        (ring.points.iter())
                            .map(|p| Point2 {
                                x: p.x - middle.x,
                                y: p.y - middle.y,
                            })
                            .collect()
                    })
                    .collect();
                points.extend(
                    samples(&rings, from.x - middle.x, columns, cell)
                        .into_iter()
                        .map(|p| {
                            let mut least = f64::MAX;
                            for ring in rings.iter().filter(|ring| ring.len() > 2) {
                                let mut a = ring[ring.len() - 1];
                                for &b in ring {
                                    least = least.min(nearest_on(a, b, p).1);
                                    a = b;
                                }
                            }
                            (p, least.sqrt() as Coord)
                        }),
                );
            }
        }
        // From the edges in, those about as far in as each other shuffled.
        // That is no order one could sort by in earnest: which comes first
        // of three may go round in a circle. So it matters how it is
        // sorted, and that is as the reference's library on the Mac does,
        // on every machine.
        let shuffled =
            |p: Point2| ((89 * 31 + p.x).wrapping_mul(31).wrapping_add(p.y)) as u64 % 191;
        crate::cxx_sort::stable_sort_by(&mut points, |a, b| {
            if (b.1 - a.1).abs() > radius {
                a.1 < b.1
            } else {
                shuffled(a.0) < shuffled(b.0)
            }
        });
        let low = bounds(points.iter().map(|(p, _)| *p)).map_or(low, |(least, _)| Point2 {
            x: least.x.min(low.x),
            y: least.y.min(low.y),
        });
        let mut found = Unheld {
            held: vec![false; points.len()],
            next: 0,
            radius,
            cell,
            low,
            at: HashMap::with_capacity(points.len()),
            points,
        };
        for index in 0..found.points.len() {
            let cell = found.cell_of(found.points[index].0);
            found.at.insert(cell, index);
        }
        Ok(found)
    }

    fn cell_of(&self, p: Point2) -> (Coord, Coord) {
        (
            (p.x - self.low.x) / self.cell,
            (p.y - self.low.y) / self.cell,
        )
    }

    /// The next that nothing holds up.
    fn next(&mut self) -> Option<Point2> {
        while *self.held.get(self.next)? {
            self.next += 1;
        }
        self.held[self.next] = true;
        Some(self.points[self.next].0)
    }

    /// Takes off what a branch with its tip at `leaf` holds up: all within
    /// the radius of it.
    ///
    /// The reference (`DistanceField::update`) goes by the corner of a
    /// point's cell first and leaves out some of those whose corner lies
    /// outside the circle: a test for the strip along the branch compares
    /// with 1 where the square of the radius is due. A few points held up
    /// already then get a branch of their own.
    fn hold(&mut self, leaf: Point2) {
        let corner = |sign: Coord| {
            self.cell_of(Point2 {
                x: (leaf.x + sign * self.radius).max(self.low.x),
                y: (leaf.y + sign * self.radius).max(self.low.y),
            })
        };
        let (low, high) = (corner(-1), corner(1));
        for row in low.1..=high.1 {
            for col in low.0..=high.0 {
                if let Some(&index) = self.at.get(&(col, row))
                    && squared(self.points[index].0, leaf) <= self.radius * self.radius
                {
                    self.held[index] = true;
                }
            }
        }
    }
}

/// The points of a grid with lines `cell` apart that lie within an area,
/// its columns counted from `from` and its rows from 0
/// (FillRectilinear.cpp `sample_grid_pattern`).
fn samples(rings: &[Vec<Point2>], from: Coord, columns: usize, cell: Coord) -> Vec<Point2> {
    let mut out = Vec::new();
    let found = crate::rectilinear::crossings(rings, columns, from, cell).unwrap_or_default();
    for (column, crossings) in found.iter().enumerate() {
        let x = from + column as Coord * cell;
        for pair in crossings.as_chunks::<2>().0 {
            let (a, b) = (pair[0].pos(), pair[1].pos());
            let mut y = a - a % cell - cell;
            while y < b {
                if y > a {
                    out.push(Point2 { x, y });
                }
                y += cell;
            }
        }
    }
    out
}

/// Grows an object's trees from the top down (`Generator::generateTrees`,
/// `generateInitialInternalOverhangs`): each layer's branches as paths.
///
/// The reference takes every layer to be as high as `layer_height`; here
/// each goes by its own.
fn trees(object: &LightningObject, how: LightningHow) -> Result<Vec<Paths>, ClipError> {
    let middle = object.frame.origin;
    let count = object.sparse.len();
    let of = |layer: usize, share: f64| {
        (object.heights[layer] * edge_geom::UNITS_PER_MM * share) as Coord
    };
    // What has no sparse fill over it and is not held up by the walls
    // either.
    let overhangs: Vec<Vec<ExPolygon>> = (0..count)
        .into_par_iter()
        .map(|layer| {
            let beside = of(layer, how.overhang);
            let off_walls = edge_clip::offset(&object.sparse[layer], -beside, Join::MITER)?;
            match object.sparse.get(layer + 1) {
                Some(above) => edge_clip::difference(&off_walls, above),
                None => Ok(off_walls),
            }
        })
        .collect::<Result<_, ClipError>>()?;
    grown(&object.sparse, &overhangs, &object.heights, middle, how)
}

/// Branches in `outlines`, given layer by layer from the bed up, that hold
/// up what `unheld` names on each; `heights` are the layers' in mm. Each
/// path ends at the junction or wall it grows from
/// (`Generator::generateTreesforSupport`).
pub fn branches_under(
    outlines: &[Vec<ExPolygon>],
    unheld: &[Vec<ExPolygon>],
    heights: &[f64],
    how: LightningHow,
) -> Result<Vec<Vec<Vec<Point2>>>, ClipError> {
    grown(outlines, unheld, heights, Point2::default(), how)
}

/// The branches of [`trees`], what is not held up once found.
fn grown(
    areas: &[Vec<ExPolygon>],
    overhangs: &[Vec<ExPolygon>],
    heights: &[f64],
    middle: Point2,
    how: LightningHow,
) -> Result<Vec<Paths>, ClipError> {
    let count = areas.len();
    let of = |layer: usize, share: f64| (heights[layer] * edge_geom::UNITS_PER_MM * share) as Coord;
    let mut out = vec![Vec::new(); count];
    let mut forest = Forest::default();
    let mut below = (count.checked_sub(1)).map(|top| Outlines::new(&areas[top], middle));
    for layer in (0..count).rev() {
        let outlines = below.take().expect("there is a layer");
        let handed = forest.roots.clone();
        let beside = of(layer, how.overhang);
        if !overhangs[layer].is_empty() {
            let unheld = Unheld::new(&overhangs[layer], middle, how.radius, outlines.low)?;
            forest.grow(unheld, &outlines, how.radius, beside);
        }
        forest.reconnect(&handed, &outlines, how.radius, beside);
        out[layer] = forest.paths();
        if layer > 0 {
            let next = Outlines::new(&areas[layer - 1], middle);
            forest = forest.below(&next, of(layer, how.prune), of(layer, how.straighten));
            below = Some(next);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use edge_geom::{Polygon, scaled, unscaled};

    use super::*;

    fn at(x: f64, y: f64) -> Point2 {
        Point2::from_mm(x, y)
    }

    fn block(x0: f64, y0: f64, x1: f64, y1: f64) -> ExPolygon {
        ExPolygon {
            contour: Polygon {
                points: vec![at(x0, y0), at(x1, y0), at(x1, y1), at(x0, y1)],
            },
            holes: Vec::new(),
        }
    }

    fn outlines(areas: &[ExPolygon]) -> Outlines {
        Outlines::new(areas, Point2::default())
    }

    /// A tree with its nodes at `points`, each hung on the one its number
    /// says; the first is the root.
    fn tree(points: &[(f64, f64, usize)]) -> Forest {
        let mut forest = Forest::default();
        for (index, &(x, y, on)) in points.iter().enumerate() {
            let node = forest.add(at(x, y), None);
            if index > 0 {
                forest.hang(node, on);
            }
        }
        forest.roots.push(0);
        forest
    }

    fn near(a: Point2, b: Point2) -> bool {
        distance(a, b) <= 2
    }

    /// Every 1 mm of a 3 mm radius: lines of 0.45 mm at 15%.
    fn how() -> LightningHow {
        LightningHow {
            radius: scaled(3.0),
            overhang: 1.0,
            prune: 1.0,
            straighten: 1.0,
        }
    }

    fn grown(sparse: Vec<Vec<ExPolygon>>, how: LightningHow) -> Vec<Paths> {
        let object = LightningObject {
            frame: Frame {
                origin: Point2::default(),
                bounds: None,
                turned: 0.0,
                body: None,
            },
            heights: vec![0.2; sparse.len()],
            sparse,
            hows: vec![how],
        };
        trees(&object, how).unwrap()
    }

    fn length(paths: &Paths) -> f64 {
        (paths.iter())
            .flat_map(|path| path.windows(2))
            .map(|pair| unscaled(distance(pair[0], pair[1])))
            .sum()
    }

    #[test]
    fn loose_ends_draw_back_by_what_is_pruned() {
        // One branch 3 mm long, and one whose last piece is shorter than
        // what goes: 0.05 mm of it, and 0.15 mm of the next.
        let mut one = tree(&[(0.0, 0.0, 0), (3.0, 0.0, 0)]);
        one.prune(0, scaled(0.2));
        assert!(near(one.nodes[1].at, at(2.8, 0.0)));
        let mut two = tree(&[(0.0, 0.0, 0), (0.0, 2.0, 0), (0.05, 2.0, 1)]);
        two.prune(0, scaled(0.2));
        assert!(two.nodes[1].children.is_empty());
        assert!(near(two.nodes[1].at, at(0.0, 1.85)));
        // A junction stays while one of its branches is longer.
        let mut three = tree(&[(0.0, 0.0, 0), (0.0, 2.0, 0), (0.1, 2.0, 1), (1.0, 2.0, 1)]);
        three.prune(0, scaled(0.2));
        assert_eq!(three.nodes[1].children, [3]);
        assert!(near(three.nodes[1].at, at(0.0, 2.0)));
        assert!(near(three.nodes[3].at, at(0.8, 2.0)));
    }

    #[test]
    fn a_bend_moves_towards_the_straight_and_goes_once_on_it() {
        // Half way along by its own length, so towards (1, 0).
        let mut bent = tree(&[(0.0, 0.0, 0), (1.0, 0.5, 0), (2.0, 0.0, 1)]);
        bent.straighten(0, scaled(0.2), Point2::default(), 0);
        assert!(near(bent.nodes[1].at, at(1.0, 0.3)));
        assert_eq!(bent.nodes[0].children, [1]);
        let mut nearly = tree(&[(0.0, 0.0, 0), (0.9, 0.1, 0), (1.8, 0.0, 1)]);
        nearly.straighten(0, scaled(0.2), Point2::default(), 0);
        assert_eq!(nearly.nodes[0].children, [2]);
        assert_eq!(nearly.nodes[2].parent, Some(0));
    }

    #[test]
    fn a_way_out_is_cut_where_it_crosses_a_wall_nearest_its_end() {
        // Two areas 1 mm apart; from within the left one to within the
        // right one three walls are crossed, or only the last within reach.
        let two = outlines(&[block(0.0, 0.0, 9.0, 9.0), block(10.0, 0.0, 30.0, 9.0)]);
        let (from, to) = (at(8.0, 5.0), at(12.0, 5.0));
        assert_eq!(two.crossed(from, to, scaled(8.0)), Some(at(10.0, 5.0)));
        assert_eq!(two.crossed(to, from, scaled(8.0)), Some(at(9.0, 5.0)));
        assert_eq!(two.crossed(from, to, scaled(1.5)), None);
        assert_eq!(two.crossed(at(1.0, 1.0), at(8.0, 5.0), scaled(8.0)), None);
        assert!(two.between(from, to));
        assert!(!two.between(at(11.0, 1.0), at(29.0, 8.0)));
        assert!(two.holds(at(9.0, 5.0)) && !two.holds(at(9.5, 5.0)));
    }

    #[test]
    fn a_tree_cut_off_by_a_wall_grows_from_that_wall() {
        // The wall it grew from has moved 1 mm in.
        let mut before = tree(&[(0.0, 5.0, 0), (6.0, 5.0, 0)]);
        before.nodes[0].stood = Some(at(0.0, 5.0));
        let inside = outlines(&[block(1.0, 0.0, 20.0, 10.0)]);
        let mut below = before.below(&inside, scaled(0.2), scaled(0.2));
        assert_eq!(below.roots, [1]);
        let roots = below.roots.clone();
        below.reconnect(&roots, &inside, scaled(3.0), scaled(0.2));
        assert_eq!(below.paths(), [vec![at(5.8, 5.0), at(1.0, 5.0)]]);
    }

    /// A wall straight along an axis runs right through what stands on it.
    #[test]
    fn a_tree_stays_on_the_wall_it_stands_on() {
        let inside = outlines(&[block(1.0, 0.0, 20.0, 10.0)]);
        let mut one = tree(&[(1.0, 5.0, 0), (3.0, 6.0, 0), (4.0, 8.0, 1)]);
        assert!(one.realign(0, &inside));
        assert_eq!(one.roots, [0]);
        assert_eq!(one.nodes[0].children, [1]);
    }

    /// Two segments that only share an end do not meet, unless one goes on
    /// along the other: from beside a corner a branch can join one that
    /// stands in it.
    #[test]
    fn a_branch_may_join_one_in_a_corner() {
        let corner = at(5.0, 5.0);
        let (one, other) = ((corner, at(5.0, -5.0)), (corner, at(-5.0, 5.0)));
        assert!(!meet((at(6.0, 7.0), corner), one));
        assert!(!meet((at(6.0, 7.0), corner), other));
        assert!(meet((at(6.0, 7.0), at(5.0, 4.0)), one));
        assert!(meet((at(4.0, 3.0), at(5.0, 4.0)), one));
        assert!(meet((at(5.0, 7.0), corner), one));
    }

    #[test]
    fn a_branch_is_taken_before_a_wall_that_is_nearer() {
        let square = outlines(&[block(0.0, 0.0, 40.0, 40.0)]);
        let forest = tree(&[(0.0, 20.0, 0), (20.0, 20.0, 0)]);
        let nearby = forest.nearby(square.low);
        let ground = |x: f64, y: f64, radius: f64| {
            let (radius, beside) = (scaled(radius), scaled(0.2));
            forest.ground(at(x, y), &square, &nearby, radius, beside, None)
        };
        // 11 mm to the branch's end, 9 mm to the wall: the branch counts
        // as four radii nearer.
        assert!(matches!(ground(20.0, 31.0, 1.0), Some(Ground::Branch(1))));
        assert!(matches!(ground(20.0, 31.0, 0.1), Some(Ground::Wall(p)) if p == at(20.0, 40.0)));
        // A wall as near as that holds up what is beside it.
        assert!(matches!(ground(20.0, 39.9, 9.0), Some(Ground::Wall(_))));
    }

    #[test]
    fn a_tip_holds_up_all_within_its_radius() {
        let area = [block(0.0, 0.0, 12.0, 12.0)];
        let mut unheld =
            Unheld::new(&area, Point2::default(), scaled(3.0), Point2::default()).unwrap();
        let tip = at(6.0, 6.0);
        unheld.hold(tip);
        for ((point, _), held) in unheld.points.iter().zip(&unheld.held) {
            assert_eq!(
                *held,
                squared(*point, tip) <= scaled(3.0).pow(2),
                "{point:?}"
            );
        }
        // Half a millimetre apart: 24 columns from the left edge on, of 23
        // rows between the lower and the upper.
        assert_eq!(unheld.points.len(), 24 * 23);
    }

    #[test]
    fn a_ceiling_is_held_up_everywhere_and_the_branches_draw_back_beneath_it() {
        let area = block(-10.0, -10.0, 10.0, 10.0);
        let layers = grown(vec![vec![area.clone()]; 100], how());
        let top = layers.last().unwrap();
        // No point of the ceiling further than the radius from a branch
        // or a wall.
        for x in -9i32..=9 {
            for y in -9i32..=9 {
                let point = at(x.into(), y.into());
                let off = (top.iter())
                    .flat_map(|path| path.windows(2))
                    .map(|pair| nearest_on(pair[0], pair[1], point).1.sqrt())
                    .fold(f64::MAX, f64::min);
                let wall = scaled(10.0 - f64::from(x.abs().max(y.abs())));
                // The points are half a millimetre apart.
                assert!(off.min(wall as f64) < 3.4e6, "{x} {y}: {off}");
            }
        }
        // Each path ends on the wall or on another path.
        for (index, path) in top.iter().enumerate() {
            let end = path[path.len() - 1];
            let on_wall = end.x.abs().max(end.y.abs()) == scaled(10.0);
            let on_path =
                (top.iter().enumerate()).any(|(other, path)| other != index && path.contains(&end));
            assert!(on_wall || on_path, "{end:?}");
        }
        // Less from layer to layer, and nothing left 20 mm down but
        // roots, which lay no line.
        for pair in layers.windows(2) {
            assert!(length(&pair[0]) <= length(&pair[1]));
        }
        assert!(length(&layers[50]) > 0.0);
        assert_eq!(length(&layers[0]), 0.0);
        assert!(!shorten(&mut layers[0][0].clone(), 0));
    }

    #[test]
    fn denser_fill_has_more_branches_and_flatter_angles_keep_them_longer() {
        let stack = || vec![vec![block(-10.0, -10.0, 10.0, 10.0)]; 30];
        let total = |how| -> f64 { grown(stack(), how).iter().map(length).sum() };
        let plain = total(how());
        let dense = total(LightningHow {
            radius: scaled(1.5),
            ..how()
        });
        let slow = total(LightningHow {
            prune: 0.5,
            ..how()
        });
        assert!(dense > 1.3 * plain, "{dense} {plain}");
        assert!(slow > 1.2 * plain, "{slow} {plain}");
    }

    #[test]
    fn a_layer_s_branches_stop_short_of_what_they_grow_from() {
        let frame = Frame {
            origin: at(50.0, 50.0),
            bounds: None,
            turned: 0.0,
            body: None,
        };
        let path = vec![at(3.0, 0.0), at(1.0, 0.0), at(0.0, 0.0)];
        let short = vec![at(0.0, 0.1), at(0.0, 0.0)];
        let layer = LightningLayer {
            trees: Arc::new(Lightning {
                grown: vec![(frame, how(), vec![vec![short, path]])],
            }),
            how: how(),
            layer: 0,
        };
        assert_eq!(
            layer.lines(&frame, scaled(0.2)),
            [vec![at(3.0, 0.0), at(1.0, 0.0), at(0.2, 0.0)]]
        );
        assert_eq!(
            layer.lines(&frame, scaled(1.5)),
            [vec![at(3.0, 0.0), at(1.5, 0.0)]]
        );
        // Another object's are not laid in this one.
        let other = Frame {
            origin: at(80.0, 50.0),
            ..frame
        };
        assert!(layer.lines(&other, 0).is_empty());
    }
}
