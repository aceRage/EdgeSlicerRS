//! Gyroid, TPMS-D and TPMS-FK that grow sparser from the part's surface
//! inwards (`adaptive_infill_mode`; AdaptiveInfillField.cpp).
//!
//! An object's layers are cut into a grid of points, each with how far it
//! lies from the surface. From that every mode knows how sparse the fill is
//! to be at a point: by the depth alone (`stepped_shells`, `smooth_blend`),
//! or about the middle of the lobe it is in, a lobe being a part of a body
//! that a neck parts from the rest.

use std::collections::VecDeque;
use std::f64::consts::PI;
use std::sync::Arc;

use edge_clip::{ClipError, Join};
use edge_geom::{Coord, ExPolygon, Point2, Polygon, UNITS_PER_MM};
use rayon::prelude::*;

use crate::marching;
use crate::{Frame, Pattern};

type V = [f64; 3];

/// What the density follows (`AdaptiveInfillMode`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GradedMode {
    /// One pattern, stretched where the depth changes.
    DistanceWarp,
    /// The patterns of neighbouring densities blended into each other.
    SmoothBlend,
    /// Shells of the plain pattern, each sparser than the one round it.
    SteppedShells,
    /// The shape of each lobe.
    Lobes,
    /// The same in slices square to an axis: 0, 1 or 2 for x, y or z.
    Normal(usize),
}

impl GradedMode {
    /// The mode of this name; None for `disabled`, and for no name at all.
    pub fn named(name: &str) -> Option<Self> {
        Some(match name {
            "distance_warp" => Self::DistanceWarp,
            "smooth_blend" => Self::SmoothBlend,
            "stepped_shells" => Self::SteppedShells,
            "lobes" => Self::Lobes,
            "normal_x" => Self::Normal(0),
            "normal_y" => Self::Normal(1),
            "normal_z" => Self::Normal(2),
            _ => return None,
        })
    }

    fn axis(self) -> Option<usize> {
        match self {
            Self::Normal(axis) => Some(axis),
            _ => None,
        }
    }

    /// Whether it goes by lobes, or by the depth alone.
    fn by_lobes(self) -> bool {
        !matches!(self, Self::SteppedShells | Self::SmoothBlend)
    }

    fn by_depth(self) -> bool {
        !self.by_lobes() || self == Self::DistanceWarp
    }
}

/// How the density goes from the surface to the middle
/// (`AdaptiveInfillGradient`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gradient {
    Linear,
    Quadratic,
    Exponential,
}

/// How a region's sparse fill is graded.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Graded {
    pub mode: GradedMode,
    pub gradient: Gradient,
    /// The share of the area filled deepest inside.
    pub interior: f64,
}

/// An object as its layers are, for [`GradedFields::of`].
pub struct GradedObject<'a> {
    pub frame: Frame,
    /// Each layer's foot and top in mm and its islands on the plate.
    pub slices: Vec<(f64, f64, Vec<&'a ExPolygon>)>,
    pub modes: Vec<GradedMode>,
}

/// The fields of the objects of a plate.
#[derive(Debug)]
pub struct GradedFields {
    fields: Vec<(Frame, GradedMode, Field)>,
}

impl GradedFields {
    pub fn of(objects: &[GradedObject<'_>]) -> Self {
        let fields = (objects.iter())
            .flat_map(|object| object.modes.iter().map(move |mode| (object, *mode)))
            .collect::<Vec<_>>()
            .into_par_iter()
            .filter_map(|(object, mode)| {
                let field = Field::of(&object.slices, object.frame.origin, mode)?;
                Some((object.frame, mode, field))
            })
            .collect();
        Self { fields }
    }
}

/// What the fill of a layer is graded by.
#[derive(Clone, Debug)]
pub struct GradedLayer {
    pub fields: Arc<GradedFields>,
    pub how: Graded,
    /// Half way up the layer, in mm.
    pub middle: f64,
}

/// Alike when graded by the same fields in the same way.
impl PartialEq for GradedLayer {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.fields, &other.fields)
            && (self.how, self.middle) == (other.how, other.middle)
    }
}

impl GradedLayer {
    /// Whether each density has a part of the area to itself.
    pub(crate) fn in_shells(&self) -> bool {
        self.how.mode == GradedMode::SteppedShells
    }

    /// The field of the object that `frame` is of. None where the object is
    /// thinner than a cell: its fill is then the plain pattern.
    pub(crate) fn field(&self, frame: &Frame) -> Option<&Field> {
        (self.fields.fields.iter())
            .find(|(object, mode, _)| object.same_object(frame) && *mode == self.how.mode)
            .map(|(_, _, field)| field)
    }
}

/// At most this many points, at least this far apart in mm.
const MOST: f64 = (1 << 20) as f64;
const LEAST_CELL: f64 = 0.5;
/// Two deepest points are of two lobes when it gets shallower between them
/// than this share of the shallower.
const NECK: f64 = 0.8;
/// A lobe shallower than this share of its body's deepest is none.
const LEAST_LOBE: f64 = 0.3;
/// A lobe reaches so many times as far as the side towards its neighbour.
const LOBE_REACH: f64 = 2.0;
/// How wide two lobes' patterns run into each other, in the distance to the
/// middle over its depth.
const LOBE_BLEND: f64 = 0.1;
/// The densities of neighbouring shells, and of patterns that are blended,
/// are at most these ratios apart.
const SHELL_RATIO: f64 = 1.5;
const BLEND_RATIO: f64 = 2.5;
/// Samples of the mean depth along a ray.
const SAMPLES: usize = 32;
/// The ways from a lobe's middle that are looked along: a grid of latitude
/// and longitude, or a circle in a slice.
const POLAR: usize = 24;
const AZIMUTH: usize = 48;
/// The most lobes that are blended at a point.
const MOST_BLENDED: usize = 4;
const EPSILON: f64 = 1e-4;

fn in_mm(at: Coord) -> f64 {
    at as f64 / UNITS_PER_MM
}

/// A corner of an outline in mm, to a tenth of a micron: whether a point of
/// the grid that a wall runs through is inside, and with it where the
/// middles are, is not to hang on the nanometres the cutting leaves.
fn corner_in_mm(at: Coord) -> f64 {
    const STEP: f64 = 100.0;
    (at as f64 / STEP).round() / (UNITS_PER_MM / STEP)
}

fn add(a: V, by: f64, b: V) -> V {
    [a[0] + by * b[0], a[1] + by * b[1], a[2] + by * b[2]]
}

fn sub(a: V, b: V) -> V {
    add(a, -1.0, b)
}

fn norm(a: V) -> f64 {
    (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt()
}

#[derive(Debug)]
struct Lobe {
    middle: V,
    depth: f64,
    /// How far the surface is each way.
    reach: Vec<f32>,
    /// The mean depth over the ball each way, sampled up to the reach; for
    /// [`GradedMode::DistanceWarp`] alone.
    mean_depth: Vec<f32>,
}

#[derive(Debug)]
struct Body {
    lobes: std::ops::Range<usize>,
    /// How far its deepest point is from the surface.
    depth: f64,
}

/// How far out towards a lobe's surface a point is: 0 in the middle, 1 at
/// the surface.
#[derive(Clone, Copy)]
struct Radial {
    middle: V,
    t: f64,
    weight: f32,
}

/// The depth, or the lobes, of an object (`AdaptiveInfillField`), about
/// where its fill is laid from.
#[derive(Debug)]
pub(crate) struct Field {
    mode: GradedMode,
    /// The first point, and how far apart they are.
    low: V,
    cell: f64,
    size: [usize; 3],
    /// The body nearest each point.
    body: Vec<usize>,
    bodies: Vec<Body>,
    lobes: Vec<Lobe>,
    /// In slices, the nearest one with a body to each.
    slice: Vec<usize>,
    /// How deep each point is: 0 at the surface, 1 deepest in its body.
    depth: Vec<f32>,
}

const NOWHERE: usize = usize::MAX;

/// The points of a row to their nearest site, squared; an infinite one is
/// no site (`distance_transform_line`, after Felzenszwalb and Huttenlocher).
fn nearest_on_line(from: &[f32], to: &mut [f32], sites: &mut Vec<(usize, f64)>) {
    sites.clear();
    for (q, &f) in from.iter().enumerate() {
        if f == f32::INFINITY {
            continue;
        }
        let square = |at: usize| at as f64 * at as f64;
        let mut x = f64::NEG_INFINITY;
        while let Some(&(site, start)) = sites.last() {
            x = (f64::from(f) + square(q) - f64::from(from[site]) - square(site))
                / (2.0 * (q - site) as f64);
            if x > start {
                break;
            }
            sites.pop();
            x = f64::NEG_INFINITY;
        }
        sites.push((q, x));
    }
    if sites.is_empty() {
        to.fill(f32::INFINITY);
        return;
    }
    let mut at = 0;
    for (q, to) in to.iter_mut().enumerate() {
        while sites.get(at + 1).is_some_and(|next| next.1 < q as f64) {
            at += 1;
        }
        let site = sites[at].0;
        let off = q as f64 - site as f64;
        *to = (off * off + f64::from(from[site])) as f32;
    }
}

fn nearest_along(grid: &mut [f32], size: [usize; 3], axis: usize) {
    let strides = [1, size[0], size[0] * size[1]];
    let (one, other) = ((axis + 1) % 3, (axis + 2) % 3);
    let mut from = vec![0.0; size[axis]];
    let mut to = vec![0.0; size[axis]];
    let mut sites = Vec::new();
    for a in 0..size[one] {
        for b in 0..size[other] {
            let first = a * strides[one] + b * strides[other];
            for (i, from) in from.iter_mut().enumerate() {
                *from = grid[first + i * strides[axis]];
            }
            nearest_on_line(&from, &mut to, &mut sites);
            for (i, to) in to.iter().enumerate() {
                grid[first + i * strides[axis]] = *to;
            }
        }
    }
}

/// Marks the points inside the islands as infinitely deep.
fn mark(islands: &[&ExPolygon], origin: Point2, low: V, cell: f64, nx: usize, nodes: &mut [f32]) {
    let ny = nodes.len() / nx;
    let mm = corner_in_mm;
    let mut crossings: Vec<Vec<f64>> = vec![Vec::new(); ny];
    let index = |at: f64, most: usize| at.ceil().clamp(0.0, most as f64) as usize;
    for ring in islands.iter().flat_map(|island| island.rings()) {
        let points = &ring.points;
        for (i, a) in points.iter().enumerate() {
            let b = points[(i + 1) % points.len()];
            let (ax, ay) = (mm(a.x - origin.x), mm(a.y - origin.y));
            let (bx, by) = (mm(b.x - origin.x), mm(b.y - origin.y));
            if ay == by {
                continue;
            }
            let first = index((ay.min(by) - low[1]) / cell, ny);
            let last = index((ay.max(by) - low[1]) / cell, ny);
            for (j, row) in crossings.iter_mut().enumerate().take(last).skip(first) {
                let y = low[1] + j as f64 * cell;
                row.push(ax + (bx - ax) * (y - ay) / (by - ay));
            }
        }
    }
    for (row, nodes) in crossings.iter_mut().zip(nodes.chunks_mut(nx)) {
        row.sort_by(f64::total_cmp);
        for pair in row.as_chunks::<2>().0 {
            let from = index((pair[0] - low[0]) / cell, nx);
            let to = index((pair[1] - low[0]) / cell, nx);
            if from < to {
                nodes[from..to].fill(f32::INFINITY);
            }
        }
    }
}

/// The way of a number of the ways looked along from a lobe's middle.
fn way(number: usize, axis: Option<usize>) -> V {
    let azimuth = (number % AZIMUTH) as f64 * 2.0 * PI / AZIMUTH as f64;
    let mut way = [0.0; 3];
    match axis {
        None => {
            let polar = ((number / AZIMUTH) as f64 + 0.5) * PI / POLAR as f64;
            way[0] = polar.sin() * azimuth.cos();
            way[1] = polar.sin() * azimuth.sin();
            way[2] = polar.cos();
        }
        Some(axis) => {
            way[(axis + 1) % 3] = azimuth.cos();
            way[(axis + 2) % 3] = azimuth.sin();
        }
    }
    way
}

/// Twice the mean over each way and those next to it, for each of the
/// `count` values a way has.
fn smoothed(mut values: Vec<f64>, count: usize) -> Vec<f64> {
    let rows = values.len() / count / AZIMUTH;
    for _ in 0..2 {
        let mut out = vec![0.0; values.len()];
        for i in 0..rows {
            for j in 0..AZIMUTH {
                for k in 0..count {
                    let mut sum = 0.0;
                    for di in [-1i64, 0, 1] {
                        let row = (i as i64 + di).clamp(0, rows as i64 - 1) as usize;
                        for dj in [AZIMUTH - 1, 0, 1] {
                            sum += values[(row * AZIMUTH + (j + dj) % AZIMUTH) * count + k];
                        }
                    }
                    out[(i * AZIMUTH + j) * count + k] = sum / 9.0;
                }
            }
        }
        values = out;
    }
    values
}

impl Field {
    fn of(
        slices: &[(f64, f64, Vec<&ExPolygon>)],
        origin: Point2,
        mode: GradedMode,
    ) -> Option<Self> {
        let axis = mode.axis();
        let mut points = (slices.iter())
            .flat_map(|(_, _, islands)| islands)
            .flat_map(|island| &island.contour.points);
        let first = *points.next()?;
        let (from, to) = points.fold((first, first), |(low, high), p| {
            let low = Point2 {
                x: low.x.min(p.x),
                y: low.y.min(p.y),
            };
            let high = Point2 {
                x: high.x.max(p.x),
                y: high.y.max(p.y),
            };
            (low, high)
        });
        let mm = |p: Point2, z: f64| {
            [
                corner_in_mm(p.x - origin.x),
                corner_in_mm(p.y - origin.y),
                z,
            ]
        };
        let least = mm(from, slices.first()?.0);
        let extent = sub(mm(to, slices.last()?.1), least);

        // A point more on each side, so that the edge is outside.
        let mut cell = LEAST_CELL.max((extent[0] * extent[1] * extent[2] / MOST).cbrt());
        let sized = |cell: f64| extent.map(|long| (long / cell).ceil() as usize + 3);
        while sized(cell).iter().map(|n| *n as f64).product::<f64>() > MOST {
            cell *= 1.1;
        }
        let size = sized(cell);
        let low = least.map(|at| at - cell);
        let (sy, sz) = (size[0], size[0] * size[1]);
        let mut squares = vec![0.0f32; sz * size[2]];
        for (k, nodes) in squares.chunks_mut(sz).enumerate() {
            let z = low[2] + k as f64 * cell;
            let at = slices.partition_point(|slice| slice.1 < z);
            if let Some((foot, _, islands)) = slices.get(at)
                && z > *foot
            {
                mark(islands, origin, low, cell, sy, nodes);
            }
        }
        for along in (0..3).filter(|along| Some(*along) != axis) {
            nearest_along(&mut squares, size, along);
        }
        let mut field = Self {
            mode,
            low,
            cell,
            size,
            body: vec![NOWHERE; squares.len()],
            bodies: Vec::new(),
            lobes: Vec::new(),
            slice: Vec::new(),
            depth: Vec::new(),
        };
        field.find_bodies(&squares);
        if field.bodies.is_empty() {
            return None;
        }
        if mode.by_depth() {
            field.depth = (squares.iter().zip(&field.body))
                .map(|(square, body)| {
                    let Some(body) = field.bodies.get(*body) else {
                        return 0.0;
                    };
                    let deep = (f64::from(*square).sqrt() - 0.5).max(0.0) * cell / body.depth;
                    deep.min(1.0) as f32
                })
                .collect();
        }
        if !mode.by_lobes() {
            field.body = Vec::new();
            return Some(field);
        }
        field.measure_lobes(&squares);
        field.spread_bodies();
        Some(field)
    }

    fn position(&self, node: usize) -> V {
        let (sy, sz) = (self.size[0], self.size[0] * self.size[1]);
        let at = [node % sy, node / sy % self.size[1], node / sz];
        [0, 1, 2].map(|k| self.low[k] + self.cell * at[k] as f64)
    }

    fn node_of(&self, p: V) -> Option<usize> {
        let mut at = [0; 3];
        for (k, at) in at.iter_mut().enumerate() {
            let near = ((p[k] - self.low[k]) / self.cell).round();
            if near < 0.0 || near >= self.size[k] as f64 {
                return None;
            }
            *at = near as usize;
        }
        Some(self.node(at))
    }

    fn node(&self, at: [usize; 3]) -> usize {
        (at[2] * self.size[1] + at[1]) * self.size[0] + at[0]
    }

    /// The steps to the six points beside one, and the axis each is along.
    fn steps(&self) -> [(isize, usize); 6] {
        let (sy, sz) = (
            self.size[0] as isize,
            (self.size[0] * self.size[1]) as isize,
        );
        [(1, 0), (-1, 0), (sy, 1), (-sy, 1), (sz, 2), (-sz, 2)]
    }

    /// The bodies, points inside that are joined, and the middles of their
    /// lobes: the deepest points, those that no neck parts taken together.
    fn find_bodies(&mut self, squares: &[f32]) {
        let axis = self.mode.axis();
        let (sy, sz) = (
            self.size[0] as isize,
            (self.size[0] * self.size[1]) as isize,
        );
        let steps: Vec<isize> = (self.steps().into_iter())
            .filter(|(_, along)| Some(*along) != axis)
            .map(|(step, _)| step)
            .collect();
        let around: Vec<isize> = (0..27isize)
            .map(|k| [k % 3 - 1, k / 3 % 3 - 1, k / 9 - 1])
            .filter(|d| *d != [0; 3] && axis.is_none_or(|axis| d[axis] == 0))
            .map(|d| d[2] * sz + d[1] * sy + d[0])
            .collect();
        let beside = |node: usize, step: isize| node.wrapping_add_signed(step);
        for seed in 0..squares.len() {
            if squares[seed] == 0.0 || self.body[seed] != NOWHERE {
                continue;
            }
            let id = self.bodies.len();
            let mut nodes = vec![seed];
            self.body[seed] = id;
            let mut most = 0.0f32;
            let mut next = 0;
            while let Some(&node) = nodes.get(next) {
                next += 1;
                most = most.max(squares[node]);
                for &step in &steps {
                    let other = beside(node, step);
                    if squares[other] > 0.0 && self.body[other] == NOWHERE {
                        self.body[other] = id;
                        nodes.push(other);
                    }
                }
            }
            let first = self.lobes.len();
            if self.mode.by_lobes() {
                let mut peaks: Vec<usize> = (nodes.into_iter())
                    .filter(|&node| {
                        f64::from(squares[node]) >= LEAST_LOBE * LEAST_LOBE * f64::from(most)
                            && (around.iter())
                                .all(|&step| squares[beside(node, step)] <= squares[node])
                    })
                    .collect();
                peaks.sort_by(|&a, &b| squares[b].total_cmp(&squares[a]).then(a.cmp(&b)));
                self.find_lobes(peaks, squares);
            }
            self.bodies.push(Body {
                lobes: first..self.lobes.len(),
                depth: (f64::from(most).sqrt() - 0.5) * self.cell,
            });
        }
    }

    /// The lobes of these deepest points, deepest first: a point joins the
    /// first it sees without a neck between, and helps to say where the
    /// middle is if it is as deep.
    fn find_lobes(&mut self, mut peaks: Vec<usize>, squares: &[f32]) {
        while let Some(&front) = peaks.first() {
            let necked = |other: usize| {
                let (a, b) = (self.position(front), self.position(other));
                let least = NECK * NECK * f64::from(squares[front].min(squares[other]));
                let samples = (norm(sub(b, a)) / (0.5 * self.cell)).ceil() as usize;
                (1..samples).any(|s| {
                    let p = add(a, s as f64 / samples as f64, sub(b, a));
                    (self.node_of(p)).is_none_or(|node| f64::from(squares[node]) < least)
                })
            };
            let mut tied = vec![front];
            let mut left = Vec::new();
            for &peak in &peaks[1..] {
                if necked(peak) {
                    left.push(peak);
                } else if squares[peak].sqrt() >= squares[front].sqrt() - 1.0 {
                    tied.push(peak);
                }
            }
            peaks = left;
            let sum = (tied.iter()).fold([0.0; 3], |sum, &node| add(sum, 1.0, self.position(node)));
            let mean = sum.map(|sum| sum / tied.len() as f64);
            let off = |p: V| {
                let d = sub(p, mean);
                d[0] * d[0] + d[1] * d[1] + d[2] * d[2]
            };
            let mut middle = self.position(front);
            for &node in &tied {
                let p = self.position(node);
                if off(p) < off(middle) {
                    middle = p;
                }
            }
            self.lobes.push(Lobe {
                middle,
                depth: (f64::from(squares[front]).sqrt() - 0.5) * self.cell,
                reach: Vec::new(),
                mean_depth: Vec::new(),
            });
        }
    }

    /// How far each lobe reaches every way: to the surface, or not much
    /// past where another lobe of the body is nearer for its depth.
    fn measure_lobes(&mut self, squares: &[f32]) {
        let axis = self.mode.axis();
        let ways = AZIMUTH * if axis.is_none() { POLAR } else { 1 };
        let mut measured = Vec::with_capacity(self.lobes.len());
        for (id, body) in self.bodies.iter().enumerate() {
            for at in body.lobes.clone() {
                let lobe = &self.lobes[at];
                let mut others: Vec<(f64, &Lobe)> = (body.lobes.clone())
                    .filter(|&other| other != at)
                    .map(|other| {
                        let other = &self.lobes[other];
                        let apart = norm(sub(other.middle, lobe.middle));
                        (apart / (1.0 + other.depth / lobe.depth), other)
                    })
                    .collect();
                others.sort_by(|a, b| a.0.total_cmp(&b.0));
                let nearer = |p: V, r: f64| {
                    (others.iter().take_while(|(from, _)| *from < r))
                        .any(|(_, other)| norm(sub(p, other.middle)) / other.depth < r / lobe.depth)
                };
                let step = 0.5 * self.cell;
                let reach: Vec<f64> = (0..ways)
                    .map(|number| {
                        let way = way(number, axis);
                        let (mut r, mut limit) = (0.0, f64::INFINITY);
                        loop {
                            let p = add(lobe.middle, r + step, way);
                            let inside = (self.node_of(p))
                                .is_some_and(|node| squares[node] != 0.0 && self.body[node] == id);
                            if !inside || r + step >= limit {
                                break;
                            }
                            if limit == f64::INFINITY && nearer(p, r + step) {
                                limit = LOBE_REACH * (r + step);
                            }
                            r += step;
                        }
                        (r + 0.5 * step).min(limit).ln()
                    })
                    .collect();
                let reach: Vec<f32> = (smoothed(reach, 1).into_iter())
                    .map(|log| log.exp() as f32)
                    .collect();
                let mean_depth = if self.mode == GradedMode::DistanceWarp {
                    self.mean_depths(lobe.middle, &reach)
                } else {
                    Vec::new()
                };
                measured.push((reach, mean_depth));
            }
        }
        for (lobe, (reach, mean_depth)) in self.lobes.iter_mut().zip(measured) {
            (lobe.reach, lobe.mean_depth) = (reach, mean_depth);
        }
    }

    /// The mean depth of the ball about a lobe's middle, each way and at
    /// each sample of the reach.
    fn mean_depths(&self, middle: V, reach: &[f32]) -> Vec<f32> {
        let mut mean = Vec::with_capacity(reach.len() * (SAMPLES + 1));
        for (number, reach) in reach.iter().enumerate() {
            let way = way(number, self.mode.axis());
            let mut integral = 0.0;
            let mut before = self.depth(middle);
            mean.push(before);
            for k in 1..=SAMPLES {
                // Exact for a depth that is straight between the samples,
                // weighted by the square of the distance.
                let t0 = (k - 1) as f64 / SAMPLES as f64;
                let t1 = k as f64 / SAMPLES as f64;
                let here = self.depth(add(middle, t1 * f64::from(*reach), way));
                let b = (here - before) * SAMPLES as f64;
                let a = before - b * t0;
                integral +=
                    a * (t1.powi(3) - t0.powi(3)) / 3.0 + b * (t1.powi(4) - t0.powi(4)) / 4.0;
                before = here;
                mean.push(3.0 * integral / t1.powi(3));
            }
        }
        (smoothed(mean, SAMPLES + 1).into_iter())
            .map(|mean| mean as f32)
            .collect()
    }

    /// Gives every point outside to the body nearest by, in its own slice
    /// where the mode goes by slices.
    fn spread_bodies(&mut self) {
        let axis = self.mode.axis();
        let (sy, sz) = (self.size[0], self.size[0] * self.size[1]);
        let at = |node: usize| [node % sy, node / sy % self.size[1], node / sz];
        if let Some(axis) = axis {
            let mut has = vec![false; self.size[axis]];
            for (node, _) in (self.body.iter().enumerate()).filter(|(_, body)| **body != NOWHERE) {
                has[at(node)[axis]] = true;
            }
            self.slice = (0..has.len())
                .map(|k| {
                    (0..has.len())
                        .flat_map(|d| [k.checked_sub(d), Some(k + d)])
                        .flatten()
                        .find(|&k| has.get(k) == Some(&true))
                        .unwrap_or(k)
                })
                .collect();
        }
        if self.bodies.len() == 1 {
            self.body.fill(0);
            return;
        }
        let steps = self.steps();
        let mut queue: VecDeque<usize> = (0..self.body.len())
            .filter(|&node| self.body[node] != NOWHERE)
            .collect();
        while let Some(node) = queue.pop_front() {
            let here = at(node);
            for (step, along) in steps {
                let inside = if step > 0 {
                    here[along] + 1 < self.size[along]
                } else {
                    here[along] > 0
                };
                if !inside || Some(along) == axis {
                    continue;
                }
                let other = node.wrapping_add_signed(step);
                if self.body[other] == NOWHERE {
                    self.body[other] = self.body[node];
                    queue.push_back(other);
                }
            }
        }
    }

    /// How deep a point is, between the points of the grid.
    fn depth(&self, p: V) -> f64 {
        let mut first = [0; 3];
        let mut share = [0.0; 3];
        for k in 0..3 {
            let f = (p[k] - self.low[k]) / self.cell;
            first[k] = f.floor().clamp(0.0, (self.size[k] - 2) as f64) as usize;
            share[k] = (f - first[k] as f64).clamp(0.0, 1.0);
        }
        let mut value = 0.0;
        for corner in 0..8 {
            let far = [corner & 1, corner >> 1 & 1, corner >> 2];
            let weight = |k: usize| {
                if far[k] == 1 {
                    share[k]
                } else {
                    1.0 - share[k]
                }
            };
            let node = self.node([0, 1, 2].map(|k| first[k] + far[k]));
            value += weight(0) * weight(1) * weight(2) * f64::from(self.depth[node]);
        }
        value
    }

    /// From a middle to a point, within the slice where there are slices.
    fn offset(&self, p: V, middle: V) -> V {
        let mut d = sub(p, middle);
        if let Some(axis) = self.mode.axis() {
            d[axis] = 0.0;
        }
        d
    }

    /// How far out in a lobe a point is.
    fn radial_in(&self, lobe: &Lobe, p: V) -> f64 {
        let d = self.offset(p, lobe.middle);
        let r = norm(d);
        // Where a depth that falls off evenly has the same mean, which is
        // 1 less three quarters of it.
        let warp = |mean: f64| (4.0 / 3.0 * (1.0 - mean)).max(0.0);
        if r < EPSILON {
            return lobe
                .mean_depth
                .first()
                .map_or(0.0, |mean| warp(f64::from(*mean)));
        }
        let (row, up, azimuth) = match self.mode.axis() {
            None => {
                let polar = ((d[2] / r).clamp(-1.0, 1.0).acos() / PI * POLAR as f64 - 0.5)
                    .clamp(0.0, (POLAR - 1) as f64);
                let row = (polar as usize).min(POLAR - 2);
                (row, polar - row as f64, d[1].atan2(d[0]))
            }
            Some(axis) => (0, 0.0, d[(axis + 2) % 3].atan2(d[(axis + 1) % 3])),
        };
        let mut azimuth = azimuth * AZIMUTH as f64 / (2.0 * PI);
        if azimuth < 0.0 {
            azimuth += AZIMUTH as f64;
        }
        let first = azimuth as usize % AZIMUTH;
        let second = (first + 1) % AZIMUTH;
        let on = azimuth - azimuth.floor();
        let between = |at: &dyn Fn(usize) -> f64| {
            let of_row = |row: usize| {
                at(row * AZIMUTH + first) * (1.0 - on) + at(row * AZIMUTH + second) * on
            };
            if up > 0.0 {
                of_row(row) * (1.0 - up) + of_row(row + 1) * up
            } else {
                of_row(row)
            }
        };
        let tau = r / between(&|way| f64::from(lobe.reach[way]));
        if lobe.mean_depth.is_empty() {
            return tau;
        }
        warp(between(&|way| {
            let mean = &lobe.mean_depth[way * (SAMPLES + 1)..][..=SAMPLES];
            // Past the surface nothing is deep.
            if tau >= 1.0 {
                return f64::from(mean[SAMPLES]) / (tau * tau * tau);
            }
            let x = tau * SAMPLES as f64;
            let k = (x as usize).min(SAMPLES - 1);
            f64::from(mean[k]) + f64::from(mean[k + 1] - mean[k]) * (x - k as f64)
        }))
    }

    /// How far out a point is in the lobe it is in and, near the sides
    /// between them, in those beside it; between slices, in both.
    fn radials(&self, p: V, out: &mut Vec<Radial>) {
        out.clear();
        let mut at = [0; 3];
        for (k, at) in at.iter_mut().enumerate() {
            let near = ((p[k] - self.low[k]) / self.cell).round();
            *at = near.clamp(0.0, (self.size[k] - 1) as f64) as usize;
        }
        let Some(axis) = self.mode.axis() else {
            self.body_radials(self.node(at), p, 1.0, out);
            return;
        };
        let f = ((p[axis] - self.low[axis]) / self.cell).clamp(0.0, (self.size[axis] - 1) as f64);
        let k = (f as usize).min(self.size[axis] - 2);
        let share = (f - k as f64) as f32;
        for (k, share) in [(k, 1.0 - share), (k + 1, share)] {
            if share > 0.0 {
                at[axis] = self.slice[k];
                self.body_radials(self.node(at), p, share, out);
            }
        }
    }

    fn body_radials(&self, node: usize, p: V, weight: f32, out: &mut Vec<Radial>) {
        let lobes = &self.lobes[self.bodies[self.body[node]].lobes.clone()];
        let radial = |lobe: &Lobe, weight: f32| Radial {
            middle: lobe.middle,
            t: self.radial_in(lobe, p),
            weight,
        };
        if let [lobe] = lobes {
            out.push(radial(lobe, weight));
            return;
        }
        // The nearest for their depth, nearest first.
        let mut nearest: Vec<(f64, &Lobe)> = Vec::with_capacity(MOST_BLENDED + 1);
        for lobe in lobes {
            let d = norm(self.offset(p, lobe.middle)) / lobe.depth;
            let place = nearest.partition_point(|other| other.0 <= d);
            if place < MOST_BLENDED {
                nearest.insert(place, (d, lobe));
                nearest.truncate(MOST_BLENDED);
            }
        }
        let blend = |d: f64| {
            let u = 0.5 - (d - nearest[0].0) / LOBE_BLEND;
            if u > 0.0 {
                u * u * (3.0 - 2.0 * u)
            } else {
                0.0
            }
        };
        let total: f64 = nearest.iter().map(|(d, _)| blend(*d)).sum();
        for (d, lobe) in &nearest {
            let share = blend(*d);
            if share > 0.0 {
                out.push(radial(lobe, (f64::from(weight) * share / total) as f32));
            }
        }
    }
}

/// How much sparser than at the surface the pattern is this deep.
fn scale_at(ratio: f64, gradient: Gradient, depth: f64) -> f64 {
    match gradient {
        Gradient::Linear => 1.0 + (ratio - 1.0) * depth,
        Gradient::Quadratic => 1.0 + (ratio - 1.0) * depth * depth,
        Gradient::Exponential => ratio.powf(depth),
    }
}

/// The densities of shells or of blended patterns, each as many times the
/// one before, from the surface at 0 to the middle at `count`.
struct Levels {
    ratio: f64,
    gradient: Gradient,
    count: usize,
}

impl Levels {
    fn new(ratio: f64, step: f64, gradient: Gradient) -> Self {
        Self {
            ratio,
            gradient,
            count: (ratio.ln().abs() / step.ln() - EPSILON).ceil().max(0.0) as usize,
        }
    }

    fn scale(&self, level: usize) -> f64 {
        if self.count == 0 {
            return 1.0;
        }
        self.ratio.powf(level as f64 / self.count as f64)
    }

    fn at(&self, depth: f64) -> f64 {
        if self.count == 0 {
            return 0.0;
        }
        self.count as f64 * scale_at(self.ratio, self.gradient, depth).ln() / self.ratio.ln()
    }
}

/// The scale of the pattern about a lobe's middle, so that its mean over
/// the ball that far out follows the gradient (`RadialScale`).
struct RadialScale {
    dimensions: i32,
    scale: Vec<f64>,
}

impl RadialScale {
    const STEPS: usize = 256;

    fn new(ratio: f64, gradient: Gradient, dimensions: i32) -> Self {
        let mut scale = vec![scale_at(ratio, gradient, 1.0)];
        let mut volume = 0.0;
        for i in 1..=Self::STEPS {
            let t0 = (i - 1) as f64 / Self::STEPS as f64;
            let t1 = i as f64 / Self::STEPS as f64;
            volume += (t1.powi(dimensions) - t0.powi(dimensions))
                * scale_at(ratio, gradient, 1.0 - 0.5 * (t0 + t1));
            scale.push(volume / t1.powi(dimensions));
        }
        Self { dimensions, scale }
    }

    fn at(&self, t: f64) -> f64 {
        if t >= 1.0 {
            // Past the surface it is as dense as there.
            let volume = t.powi(self.dimensions);
            return (self.scale[Self::STEPS] + volume - 1.0) / volume;
        }
        let x = t * Self::STEPS as f64;
        let i = (x as usize).min(Self::STEPS - 1);
        self.scale[i] + (self.scale[i + 1] - self.scale[i]) * (x - i as f64)
    }
}

/// A pattern as the surface it is a cut through, which comes round every
/// turn, and how many radians it has to the mm at a density.
fn surface_of(pattern: Pattern) -> fn(f32, f32, f32) -> f32 {
    match pattern {
        Pattern::TpmsD => |x, y, z| x.sin() * y.sin() * z.sin() - x.cos() * y.cos() * z.cos(),
        Pattern::TpmsFk => marching::fischer_koch,
        _ => |x, y, z| x.sin() * y.cos() + y.sin() * z.cos() + z.sin() * x.cos(),
    }
}

fn frequency(pattern: Pattern, density: f64, width: f64) -> f64 {
    match pattern {
        Pattern::TpmsFk => {
            2.0 * PI / (f64::from(4.18f32) * width / f64::from((density as f32).min(0.9)))
        }
        Pattern::TpmsD => f64::from(density as f32) * crate::curves::TPMS_D_DENSITY / width,
        _ => f64::from(density as f32) * crate::curves::GYROID_DENSITY / width,
    }
}

/// How the graded pattern is laid.
pub(crate) struct Laid {
    pub pattern: Pattern,
    /// The share of the area filled at the surface.
    pub density: f64,
    /// A line's spacing in mm, and how many lie side by side.
    pub spacing: f64,
    pub beside: usize,
    /// The angle the bounds are turned back by.
    pub angle: f64,
}

/// The lines of a graded pattern over `bounds`, which are turned back by
/// the fill's angle, as rings (`make_adaptive_tpms`).
pub(crate) fn lines(
    field: &Field,
    layer: &GradedLayer,
    laid: &Laid,
    (mut low, mut high): (Point2, Point2),
) -> Vec<Vec<Point2>> {
    const CELL: Coord = marching::WINDOW * marching::PIXEL;
    let how = &layer.how;
    let width = laid.beside as f64 * laid.spacing;
    let surface = frequency(laid.pattern, laid.density, width);
    let interior = frequency(laid.pattern, how.interior, width);
    if !(surface > 0.0 && interior > 0.0) {
        return Vec::new();
    }
    let equation = surface_of(laid.pattern);
    let ratio = (interior / surface).max(1e-3);
    let axis = field.mode.axis();
    let scale = RadialScale::new(ratio, how.gradient, if axis.is_none() { 3 } else { 2 });
    let levels = Levels::new(ratio, BLEND_RATIO, how.gradient);
    // A cell round the bounds for the rings to close in, and the same grid
    // for every area.
    low = grid_corner(low, CELL);
    (high.x, high.y) = (high.x + CELL, high.y + CELL);

    let angle = f64::from(laid.angle as f32);
    let (sin, cos) = angle.sin_cos();
    let z = layer.middle;
    let raster = marching::Raster {
        rows: (high.y - low.y) / marching::PIXEL,
        cols: (high.x - low.x) / marching::PIXEL,
        window: marching::WINDOW,
        above: 0.0,
    };
    let mm = in_mm;
    let place = |(row, col): (i64, i64)| Point2 {
        x: col * marching::PIXEL + low.x,
        y: row * marching::PIXEL + low.y,
    };
    let radials = std::cell::RefCell::new(Vec::with_capacity(2 * MOST_BLENDED));
    let value = |row: i64, col: i64| -> f32 {
        let p = place((row, col));
        let (x, y) = (mm(p.x), mm(p.y));
        let part = [cos * x - sin * y, sin * x + cos * y, z];
        if field.mode == GradedMode::SmoothBlend {
            // The plain patterns of the two densities about the one wanted.
            let plain = |level: usize| {
                let frequency = surface * levels.scale(level);
                equation(
                    (frequency * x) as f32,
                    (frequency * y) as f32,
                    (frequency * z) as f32,
                )
            };
            if levels.count == 0 {
                return plain(0);
            }
            let level = levels.at(field.depth(part)).clamp(0.0, levels.count as f64);
            let first = (level as usize).min(levels.count - 1);
            let u = level - first as f64;
            let share = u * u * (3.0 - 2.0 * u);
            let mut value = 0.0;
            if share < 1.0 {
                value += (1.0 - share) * f64::from(plain(first));
            }
            if share > 0.0 {
                value += share * f64::from(plain(first + 1));
            }
            return value as f32;
        }
        let mut radials = radials.borrow_mut();
        field.radials(part, &mut radials);
        (radials.iter()).fold(0.0, |value, radial| {
            let by = surface * scale.at(radial.t);
            let mut q = sub(part, radial.middle).map(|d| by * d);
            if let Some(axis) = axis {
                q[axis] = interior * part[axis];
            }
            value
                + radial.weight
                    * equation(
                        (cos * q[0] + sin * q[1]) as f32,
                        (cos * q[1] - sin * q[0]) as f32,
                        q[2] as f32,
                    )
        })
    };
    // A loop narrower than two lines is a blob.
    let least = 2.0 * PI * laid.spacing * UNITS_PER_MM;
    (raster.rings(&value).into_iter())
        .map(|ring| {
            let mut ring: Vec<Point2> = ring.into_iter().map(place).collect();
            ring.push(ring[0]);
            marching::thinned(&ring, marching::TOLERANCE)
        })
        .filter(|ring| {
            let long: f64 = (ring.windows(2))
                .map(|p| ((p[1].x - p[0].x) as f64).hypot((p[1].y - p[0].y) as f64))
                .sum();
            long >= least
        })
        .collect()
}

/// A corner a cell off, moved out to the grid of cells.
fn grid_corner(low: Point2, cell: Coord) -> Point2 {
    let out = |at: Coord| (at - cell).div_euclid(cell) * cell;
    Point2 {
        x: out(low.x),
        y: out(low.y),
    }
}

/// The parts of an area that each density of `stepped_shells` fills, from
/// the surface inwards, each half a line in from its edge
/// (`fill_adaptive_infill_shells`). `origin` is where the fill is laid from,
/// and a line is laid at `density` and `spacing` at the surface.
pub(crate) fn shells(
    field: &Field,
    layer: &GradedLayer,
    area: &ExPolygon,
    origin: Point2,
    (density, spacing): (f64, f64),
) -> Result<Vec<(ExPolygon, f64)>, ClipError> {
    /// The grid's cells are half a mm, and a pixel a tenth of one.
    const PIXEL: Coord = 50_000;
    const WINDOW: i64 = 10;
    let how = &layer.how;
    let ratio = f64::from(how.interior as f32 / density as f32);
    let levels = Levels::new(ratio, SHELL_RATIO, how.gradient);
    let mut parts: Vec<(Vec<ExPolygon>, f64)> = Vec::new();
    if levels.count == 0 {
        parts.push((vec![area.clone()], density));
    } else {
        let Some(&first) = area.contour.points.first() else {
            return Ok(Vec::new());
        };
        let (from, to) = (area.contour.points.iter()).fold((first, first), |(low, high), p| {
            let low = Point2 {
                x: low.x.min(p.x),
                y: low.y.min(p.y),
            };
            let high = Point2 {
                x: high.x.max(p.x),
                y: high.y.max(p.y),
            };
            (low, high)
        });
        let cell = WINDOW * PIXEL;
        // The grid is the fill's own, the same for every area.
        let corner = Point2 {
            x: from.x - origin.x,
            y: from.y - origin.y,
        };
        let corner = grid_corner(corner, cell);
        let low = Point2 {
            x: corner.x + origin.x,
            y: corner.y + origin.y,
        };
        let place = |(row, col): (i64, i64)| Point2 {
            x: col * PIXEL + low.x,
            y: row * PIXEL + low.y,
        };
        let value = |row: i64, col: i64| {
            let mm = in_mm;
            let (x, y) = (mm(col * PIXEL + corner.x), mm(row * PIXEL + corner.y));
            levels.at(field.depth([x, y, layer.middle])) as f32
        };
        // Each density takes what is deeper than half way between it and
        // the one before.
        let mut left = vec![area.clone()];
        for level in 0..levels.count {
            if left.is_empty() {
                break;
            }
            let raster = marching::Raster {
                rows: (to.y + cell - low.y) / PIXEL,
                cols: (to.x + cell - low.x) / PIXEL,
                window: WINDOW,
                above: (level as f64 + 0.5) as f32,
            };
            let deeper: Vec<Polygon> = (raster.rings(&value).into_iter())
                .map(|ring| Polygon {
                    points: ring.into_iter().map(place).collect(),
                })
                .collect();
            let inner = edge_clip::intersection(&edge_clip::union(&deeper)?, &left)?;
            let outer = edge_clip::difference(&left, &inner)?;
            parts.push((outer, f64::from((density * levels.scale(level)) as f32)));
            left = inner;
        }
        if !left.is_empty() {
            parts.push((left, how.interior));
        }
    }
    let inset = (-0.5 * spacing * UNITS_PER_MM) as Coord;
    let mut out = Vec::new();
    for (areas, density) in parts {
        let inside = edge_clip::offset(&areas, inset, Join::MITER)?;
        out.extend(inside.into_iter().map(|area| (area, density)));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(x: f64, y: f64, w: f64, h: f64) -> ExPolygon {
        ExPolygon {
            contour: Polygon {
                points: [(x, y), (x + w, y), (x + w, y + h), (x, y + h)]
                    .map(|(x, y)| Point2::from_mm(x, y))
                    .to_vec(),
            },
            holes: Vec::new(),
        }
    }

    fn field(islands: &[ExPolygon], tall: f64, mode: GradedMode) -> Field {
        let slices: Vec<_> = (0..(tall / 0.2).round() as usize)
            .map(|k| {
                (
                    0.2 * k as f64,
                    0.2 * (k + 1) as f64,
                    islands.iter().collect(),
                )
            })
            .collect();
        Field::of(&slices, Point2 { x: 0, y: 0 }, mode).unwrap()
    }

    #[test]
    fn it_is_deepest_in_the_middle_of_a_body() {
        let cube = [square(-10.0, -10.0, 20.0, 20.0)];
        let field = field(&cube, 20.0, GradedMode::SmoothBlend);
        assert!(field.depth([0.0, 0.0, 10.0]) > 0.95);
        // Half way to a side, and to the top.
        for p in [[5.0, 0.0, 10.0], [0.0, -5.0, 10.0], [0.0, 0.0, 15.0]] {
            assert!((field.depth(p) - 0.5).abs() < 0.06, "{}", field.depth(p));
        }
        assert!(field.depth([9.9, 0.0, 10.0]) < 0.06);
        // Nothing is thick enough here for a grid's points to lie in it.
        let thin = [square(0.1, 0.1, 0.1, 0.1)];
        let slices = vec![(0.0, 0.2, vec![&thin[0]])];
        let none = Field::of(&slices, Point2 { x: 0, y: 0 }, GradedMode::Lobes);
        assert!(none.is_none());
    }

    #[test]
    fn a_neck_parts_two_lobes_and_a_gap_two_bodies() {
        // Two blocks with a bridge between, a third apart from them.
        let islands = [
            ExPolygon {
                contour: Polygon {
                    points: [
                        (0.0, 0.0),
                        (12.0, 0.0),
                        (12.0, 5.0),
                        (18.0, 5.0),
                        (18.0, 0.0),
                        (30.0, 0.0),
                        (30.0, 12.0),
                        (18.0, 12.0),
                        (18.0, 7.0),
                        (12.0, 7.0),
                        (12.0, 12.0),
                        (0.0, 12.0),
                    ]
                    .map(|(x, y)| Point2::from_mm(x, y))
                    .to_vec(),
                },
                holes: Vec::new(),
            },
            square(40.0, 0.0, 12.0, 12.0),
        ];
        let field = field(&islands, 12.0, GradedMode::Lobes);
        let lobes: Vec<usize> = field.bodies.iter().map(|body| body.lobes.len()).collect();
        assert_eq!(lobes, [2, 1]);
        let mut out = Vec::new();
        field.radials([6.0, 6.0, 6.0], &mut out);
        assert_eq!(out.len(), 1);
        assert!(out[0].t < 0.1 && (out[0].middle[0] - 6.0).abs() < 0.6);
        // At the surface it is all the way out.
        field.radials([0.2, 6.0, 6.0], &mut out);
        assert!((out[0].t - 1.0).abs() < 0.15, "{}", out[0].t);
        // Half way over the bridge both have their share.
        let (one, other) = (field.lobes[0].middle, field.lobes[1].middle);
        field.radials(add(one, 0.5, sub(other, one)), &mut out);
        assert_eq!(out.len(), 2);
        assert!((out[0].weight + out[1].weight - 1.0).abs() < 1e-6);
        // Between the bodies it goes by the nearer.
        field.radials([38.0, 6.0, 6.0], &mut out);
        assert!((out[0].middle[0] - 46.0).abs() < 0.6);
    }

    #[test]
    fn shells_get_sparser_inwards_and_fill_the_area() {
        let cube = [square(-15.0, -15.0, 30.0, 30.0)];
        let fields = GradedFields {
            fields: vec![(
                Frame {
                    origin: Point2 { x: 0, y: 0 },
                    bounds: None,
                    turned: 0.0,
                    body: None,
                },
                GradedMode::SteppedShells,
                field(&cube, 30.0, GradedMode::SteppedShells),
            )],
        };
        let layer = GradedLayer {
            fields: Arc::new(fields),
            how: Graded {
                mode: GradedMode::SteppedShells,
                gradient: Gradient::Linear,
                interior: 0.05,
            },
            middle: 15.0,
        };
        let frame = Frame {
            origin: Point2 { x: 0, y: 0 },
            bounds: None,
            turned: 0.4,
            body: None,
        };
        let field = layer.field(&frame).unwrap();
        let shells = shells(field, &layer, &cube[0], frame.origin, (0.2, 0.4)).unwrap();
        // 4 times as dense in steps of at most 1.5: four steps, five shells.
        let densities: Vec<f64> = shells.iter().map(|shell| shell.1).collect();
        assert_eq!(densities.len(), 5);
        assert!((densities[0] - 0.2).abs() < 1e-6 && (densities[4] - 0.05).abs() < 1e-6);
        assert!(densities.windows(2).all(|pair| pair[1] < pair[0]));
        let area: f64 = shells.iter().map(|shell| shell.0.area_mm2()).sum();
        assert!((780.0..900.0).contains(&area), "{area}");
    }

    #[test]
    fn a_graded_pattern_has_fewer_lines_inside() {
        let cube = [square(-15.0, -15.0, 30.0, 30.0)];
        for mode in [
            GradedMode::DistanceWarp,
            GradedMode::SmoothBlend,
            GradedMode::Lobes,
            GradedMode::Normal(2),
        ] {
            let field = field(&cube, 30.0, mode);
            let layer = GradedLayer {
                fields: Arc::new(GradedFields { fields: Vec::new() }),
                how: Graded {
                    mode,
                    gradient: Gradient::Linear,
                    interior: 0.05,
                },
                middle: 15.0,
            };
            for pattern in [Pattern::Gyroid, Pattern::TpmsD, Pattern::TpmsFk] {
                let laid = Laid {
                    pattern,
                    density: 0.3,
                    spacing: 0.4,
                    beside: 1,
                    angle: 0.0,
                };
                let bounds = (Point2::from_mm(-15.0, -15.0), Point2::from_mm(15.0, 15.0));
                let rings = lines(&field, &layer, &laid, bounds);
                // Metres in the middle ninth against an outer one.
                let long = |x: f64, y: f64| -> f64 {
                    (rings.iter().flat_map(|ring| ring.windows(2)))
                        .filter(|p| {
                            let at = |v: i64| v as f64 / UNITS_PER_MM;
                            (at(p[0].x) - x).abs() < 5.0 && (at(p[0].y) - y).abs() < 5.0
                        })
                        .map(|p| ((p[1].x - p[0].x) as f64).hypot((p[1].y - p[0].y) as f64))
                        .sum()
                };
                let (inside, outside) = (long(0.0, 0.0), long(-9.9, -9.9));
                assert!(
                    inside < 0.8 * outside,
                    "{mode:?} {pattern:?} {inside} {outside}"
                );
            }
        }
    }
}
