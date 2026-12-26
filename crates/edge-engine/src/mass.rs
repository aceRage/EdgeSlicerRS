//! Where the material of a model or of a print lies: its weight, its
//! centre of mass and its moments of inertia ("Show Center of Mass";
//! ConnectedBodies.cpp `solid_bodies`, GCodeProcessor.cpp
//! `add_object_mass`, GCode.cpp's locator of a line's object).

use edge_clip::ClipError;
use edge_config::Settings;
use edge_geom::{ExPolygon, Point2, Polygon, scaled, unscaled};
use edge_mesh::{Mesh, Transform};
use rayon::prelude::*;

use crate::{Feature, MoveKind, Sliced, Toolpath};

type V = [f64; 3];

/// A filament that does not say how dense it is, in g/cm³.
pub const USUAL_DENSITY: f64 = 1.245;

/// Material, by its weight and how it is spread about the origin.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sum {
    /// In mg, and in mm³.
    pub mass: f64,
    pub volume: f64,
    /// The sum of each bit's weight by its place, and of its weight by
    /// each two of its coordinates.
    pub first: V,
    pub second: [V; 3],
}

impl Sum {
    pub fn add(&mut self, other: &Sum) {
        self.mass += other.mass;
        self.volume += other.volume;
        for i in 0..3 {
            self.first[i] += other.first[i];
            for j in 0..3 {
                self.second[i][j] += other.second[i][j];
            }
        }
    }

    /// The centre of mass.
    pub fn centre(&self) -> V {
        self.first.map(|sum| sum / self.mass)
    }

    /// The moments of inertia about the axes through the centre, in g·mm².
    pub fn inertia(&self) -> V {
        let centre = self.centre();
        let [x, y, z] = std::array::from_fn(|i| {
            (self.second[i][i] / self.mass - centre[i] * centre[i]).max(0.0)
        });
        [y + z, x + z, x + y].map(|spread| spread * self.mass / 1000.0)
    }

    /// The same material moved, turned and scaled: scaled, there is more of
    /// it.
    pub fn placed(&self, by: &Transform) -> Sum {
        let more = by.determinant().abs();
        let rows = &by.rows;
        let mass = self.mass * more;
        // Of the turned alone, then moved by `t`.
        let first: V =
            std::array::from_fn(|c| more * (0..3).map(|i| self.first[i] * rows[i][c]).sum::<f64>());
        let t = rows[3];
        let second = std::array::from_fn(|c| {
            std::array::from_fn(|d| {
                let turned: f64 = (0..9)
                    .map(|at| self.second[at / 3][at % 3] * rows[at / 3][c] * rows[at % 3][d])
                    .sum();
                more * turned + first[c] * t[d] + first[d] * t[c] + mass * t[c] * t[d]
            })
        });
        Sum {
            mass,
            volume: self.volume * more,
            first: std::array::from_fn(|c| first[c] + mass * t[c]),
            second,
        }
    }

    /// A line of material from one place to another.
    fn line(from: V, to: V, volume: f64, density: f64) -> Sum {
        let mass = volume * density;
        Sum {
            mass,
            volume,
            first: std::array::from_fn(|i| mass * (from[i] + to[i]) / 2.0),
            second: std::array::from_fn(|i| {
                std::array::from_fn(|j| {
                    let ends = from[i] * from[j] + to[i] * to[j];
                    mass / 3.0 * (ends + (from[i] * to[j] + to[i] * from[j]) / 2.0)
                })
            }),
        }
    }
}

/// What a closed mesh holds, of `density` in g/cm³.
pub fn of_mesh(mesh: &Mesh, density: f64) -> Sum {
    let mut out = Sum::default();
    // The tetrahedron each triangle makes with the origin.
    for index in 0..mesh.triangles.len() {
        let [a, b, c] = mesh.triangle(index).map(|p| p.map(f64::from));
        let volume = (a[0] * (b[1] * c[2] - b[2] * c[1])
            + a[1] * (b[2] * c[0] - b[0] * c[2])
            + a[2] * (b[0] * c[1] - b[1] * c[0]))
            / 6.0;
        let sum: V = std::array::from_fn(|i| a[i] + b[i] + c[i]);
        out.volume += volume;
        for i in 0..3 {
            out.first[i] += volume * density * sum[i] / 4.0;
            for j in 0..3 {
                let corners = a[i] * a[j] + b[i] * b[j] + c[i] * c[j];
                out.second[i][j] += volume * density / 20.0 * (corners + sum[i] * sum[j]);
            }
        }
    }
    out.mass = out.volume * density;
    out
}

/// One piece of an assembly that nothing joins to the rest.
#[derive(Clone, Debug)]
pub struct Piece {
    pub sum: Sum,
    /// Its outline from above, and from where to where it reaches.
    hull: Polygon,
    z: [f64; 2],
}

impl Piece {
    /// The box it fills once placed: its least and greatest corners.
    pub fn reach(&self, by: &Transform) -> [V; 2] {
        let corners = (self.hull.points.iter())
            .flat_map(|p| self.z.map(|z| by.apply([unscaled(p.x), unscaled(p.y), z])));
        around(corners)
    }
}

/// The box round some points.
pub fn around(points: impl IntoIterator<Item = V>) -> [V; 2] {
    let none = [[f64::INFINITY; 3], [f64::NEG_INFINITY; 3]];
    (points.into_iter()).fold(none, |[low, high], p| {
        [
            std::array::from_fn(|i| low[i].min(p[i])),
            std::array::from_fn(|i| high[i].max(p[i])),
        ]
    })
}

/// A flat area's own sums: its size, and its size by x, y, x², y² and xy.
fn of_area(area: &ExPolygon) -> [f64; 6] {
    let mut out = [0.0; 6];
    for ring in std::iter::once(&area.contour).chain(&area.holes) {
        let place = |p: &Point2| (unscaled(p.x), unscaled(p.y));
        let Some(mut before) = ring.points.last().map(place) else {
            continue;
        };
        for (x, y) in ring.points.iter().map(place) {
            let (u, v) = std::mem::replace(&mut before, (x, y));
            let cross = u * y - v * x;
            let own = [
                1.0 / 2.0,
                (u + x) / 6.0,
                (v + y) / 6.0,
                (u * u + u * x + x * x) / 12.0,
                (v * v + v * y + y * y) / 12.0,
                (u * v + x * y + (u * y + x * v) / 2.0) / 12.0,
            ];
            for (out, own) in out.iter_mut().zip(own) {
                *out += cross * own;
            }
        }
    }
    out
}

/// A slab over an area, `thick` mm of it about `z`.
fn slab(area: &ExPolygon, z: f64, thick: f64, density: f64) -> Sum {
    let [size, x, y, xx, yy, xy] = of_area(area);
    let volume = size * thick;
    let mass = volume * density;
    let by = thick * density;
    let zz = size * (z * z + thick * thick / 12.0);
    Sum {
        mass,
        volume,
        first: [x * by, y * by, mass * z],
        second: [
            [xx * by, xy * by, x * z * by],
            [xy * by, yy * by, y * z * by],
            [x * z * by, y * z * by, zz * by],
        ],
    }
}

fn outlines(mesh: &Mesh, planes: &[f64]) -> Result<Vec<Vec<ExPolygon>>, ClipError> {
    (edge_slice::slice(mesh, planes).into_par_iter())
        .map(|layer| edge_clip::union(&layer.polygons))
        .collect()
}

/// What an object of several parts, or with some cut out of it, holds:
/// each piece of it that nothing joins to the others. The parts come in the
/// object's order, each with its density: where two overlap the later one
/// prints. Cut into `slabs`, as the reference does it.
pub fn of_parts(
    parts: &[(Mesh, f64)],
    cut_out: &[Mesh],
    slabs: usize,
) -> Result<Vec<Piece>, ClipError> {
    let ends = (parts.iter().filter_map(|(mesh, _)| mesh.bounds()))
        .map(|(low, high)| [f64::from(low[2]), f64::from(high[2])])
        .reduce(|a, b| [a[0].min(b[0]), a[1].max(b[1])]);
    let Some([low, high]) = ends.filter(|[low, high]| low < high && slabs > 0) else {
        return Ok(Vec::new());
    };
    let thick = (high - low) / slabs as f64;
    let planes: Vec<f64> = (0..slabs)
        .map(|at| low + (at as f64 + 0.5) * thick)
        .collect();
    let of = (parts.iter())
        .map(|(mesh, _)| outlines(mesh, &planes))
        .collect::<Result<Vec<_>, _>>()?;
    let out_of = (cut_out.iter())
        .map(|mesh| outlines(mesh, &planes))
        .collect::<Result<Vec<_>, _>>()?;
    type Laid = (Vec<ExPolygon>, Vec<Sum>);
    let layers = (0..slabs)
        .into_par_iter()
        .map(|at| -> Result<Laid, ClipError> {
            let gone: Vec<ExPolygon> = out_of.iter().flat_map(|own| own[at].clone()).collect();
            let all: Vec<ExPolygon> = of.iter().flat_map(|own| own[at].clone()).collect();
            let islands = edge_clip::difference(&edge_clip::union_ex(&all)?, &gone)?;
            let mut sums = vec![Sum::default(); islands.len()];
            // The later part has what two share.
            let mut later = gone;
            for (own, (_, density)) in of.iter().zip(parts).rev() {
                for area in edge_clip::difference(&own[at], &later)? {
                    let Some(&corner) = area.contour.points.first() else {
                        continue;
                    };
                    if let Some(island) = nearest(&islands, corner) {
                        sums[island].add(&slab(&area, planes[at], thick, *density));
                    }
                }
                later = edge_clip::union_ex(&[&later[..], &own[at]].concat())?;
            }
            Ok((islands, sums))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let islands: Vec<&[ExPolygon]> = layers.iter().map(|(islands, _)| &islands[..]).collect();
    let (of, count) = crate::connected::joined(&islands, &|_, _| 0)?;
    let mut out: Vec<(Sum, Vec<Point2>, [f64; 2])> = vec![
        (
            Sum::default(),
            Vec::new(),
            [f64::INFINITY, f64::NEG_INFINITY]
        );
        count
    ];
    for (at, (islands, sums)) in layers.iter().enumerate() {
        for ((island, sum), piece) in islands.iter().zip(sums).zip(&of[at]) {
            let (whole, points, [from, to]) = &mut out[*piece];
            whole.add(sum);
            points.extend(&island.contour.points);
            *from = from.min(planes[at] - thick / 2.0);
            *to = to.max(planes[at] + thick / 2.0);
        }
    }
    Ok((out.into_iter())
        .filter(|(sum, ..)| sum.mass > 0.0)
        .map(|(sum, points, z)| Piece {
            sum,
            hull: edge_geom::convex_hull(points),
            z,
        })
        .collect())
}

/// Whether a point is in an area, or on its edge.
fn holds(area: &ExPolygon, p: Point2) -> bool {
    let mut inside = false;
    for ring in std::iter::once(&area.contour).chain(&area.holes) {
        for (a, b) in ring.points.iter().zip(ring.points.iter().cycle().skip(1)) {
            if (a.y > p.y) != (b.y > p.y) {
                let along = (p.y - a.y) as f64 / (b.y - a.y) as f64;
                if (p.x as f64) < a.x as f64 + along * (b.x - a.x) as f64 {
                    inside = !inside;
                }
            }
        }
    }
    inside
}

/// How far a point is from the edge of an area, squared.
fn off(area: &ExPolygon, p: Point2) -> f64 {
    let mut least = f64::INFINITY;
    for ring in std::iter::once(&area.contour).chain(&area.holes) {
        for (a, b) in ring.points.iter().zip(ring.points.iter().cycle().skip(1)) {
            let (dx, dy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
            let (px, py) = ((p.x - a.x) as f64, (p.y - a.y) as f64);
            let long = dx * dx + dy * dy;
            let along = if long > 0.0 {
                ((px * dx + py * dy) / long).clamp(0.0, 1.0)
            } else {
                0.0
            };
            least = least.min((px - along * dx).powi(2) + (py - along * dy).powi(2));
        }
    }
    least
}

/// The island a point is in, else the one it is nearest.
fn nearest(islands: &[ExPolygon], p: Point2) -> Option<usize> {
    if islands.len() < 2 {
        return (!islands.is_empty()).then_some(0);
    }
    (islands.iter().position(|island| holds(island, p))).or_else(|| {
        (islands.iter().enumerate())
            .map(|(at, island)| (off(island, p), at))
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, at)| at)
    })
}

/// What a mass is of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Of {
    Plate,
    /// A copy, by its place among the plate's.
    Object(usize),
    /// What holds a copy up, and its raft.
    Support(usize),
    /// One of the pieces a copy is in.
    Piece(usize, usize),
}

/// The material laid for one of these, layer by layer of the toolpath.
#[derive(Clone, Debug)]
pub struct Laid {
    pub of: Of,
    /// Of an object of several parts, or with some cut out of it.
    pub assembly: bool,
    /// All that is laid of it up to each layer, that one with it.
    pub up_to: Vec<Sum>,
    /// The box its lines fill, going by their middles.
    pub reach: [V; 2],
}

/// Who each line of a print is laid for.
struct Owners<'a> {
    /// Each copy's bounds from above.
    copies: &'a [(Point2, Point2, Point2)],
    /// Which of them more than one copy's bounds reach into.
    crowded: Vec<bool>,
    layers: Vec<&'a [ExPolygon]>,
    tops: Vec<f64>,
    assembly: Vec<bool>,
    /// The piece each island is of, layer by layer, and how many pieces
    /// each copy is in; empty where no copy is an assembly.
    pieces: Vec<Vec<usize>>,
    /// Of each piece, its place among its copy's.
    place: Vec<usize>,
    count: Vec<usize>,
}

fn within(&(low, high, _): &(Point2, Point2, Point2), p: Point2) -> bool {
    low.x <= p.x && p.x <= high.x && low.y <= p.y && p.y <= high.y
}

impl<'a> Owners<'a> {
    fn of(sliced: &'a Sliced) -> Result<Self, ClipError> {
        let copies = sliced.copies_from_above();
        let count = copies.len().max(1);
        let crowded = (copies.iter().enumerate())
            .map(|(at, (low, high, _))| {
                (copies.iter().enumerate()).any(|(other, (from, to, _))| {
                    other != at
                        && from.x <= high.x
                        && low.x <= to.x
                        && from.y <= high.y
                        && low.y <= to.y
                })
            })
            .collect();
        let mut parts = vec![(0, false); count];
        for body in &sliced.bodies {
            if let Some(own) = parts.get_mut(body.object.unwrap_or(0)) {
                own.0 += 1;
                own.1 |= body.negative.is_some();
            }
        }
        let assembly: Vec<bool> = (parts.into_iter())
            .map(|(parts, cut)| parts > 1 || cut)
            .collect();
        let layers: Vec<&[ExPolygon]> = (sliced.layers.iter())
            .map(|layer| &layer.regions[..])
            .collect();
        let owner = |at: usize, island: usize| -> usize {
            (layers[at][island].contour.points.first())
                .map_or(0, |&p| crate::pipeline::owner_of(copies, p))
        };
        let (mut pieces, mut place, mut in_all) = (Vec::new(), Vec::new(), vec![0; count]);
        if assembly.contains(&true) {
            let (of, all) = crate::connected::joined(&layers, &owner)?;
            place = vec![usize::MAX; all];
            for (at, layer) in of.iter().enumerate() {
                for (island, &piece) in layer.iter().enumerate() {
                    if place[piece] == usize::MAX {
                        let copy = owner(at, island);
                        place[piece] = in_all[copy];
                        in_all[copy] += 1;
                    }
                }
            }
            pieces = of;
        }
        Ok(Self {
            copies,
            crowded,
            tops: (0..layers.len()).map(|at| sliced.top_of(at)).collect(),
            layers,
            assembly,
            pieces,
            place,
            count: in_all,
        })
    }

    /// The copy a line of a part is laid for, and which of its pieces.
    fn part(&self, middle: Point2, top: f64) -> (usize, Option<usize>) {
        // The first layer that is as high, but for a rounding.
        let layer = self.tops.partition_point(|own| *own < top - 0.002);
        let layer = layer.min(self.layers.len().saturating_sub(1));
        let alone = (self.copies.iter())
            .position(|copy| within(copy, middle))
            .filter(|&copy| !self.crowded[copy]);
        if let Some(copy) = alone.filter(|&copy| !self.assembly[copy] || self.count[copy] < 2) {
            return (copy, None);
        }
        let island = (self.layers.get(layer)).and_then(|islands| nearest(islands, middle));
        let by = (island.and_then(|island| self.layers[layer][island].contour.points.first()))
            .copied()
            .unwrap_or(middle);
        let copy = alone.unwrap_or_else(|| crate::pipeline::owner_of(self.copies, by));
        let piece = (island.filter(|_| self.assembly[copy] && self.count[copy] > 1))
            .map(|island| self.place[self.pieces[layer][island]]);
        (copy, piece)
    }

    /// The copy a line of a support is laid for: whose bounds it is in, by
    /// the nearest middle where there are several, else whose it is
    /// nearest.
    fn support(&self, middle: Point2) -> usize {
        let gap = |&(low, high, _): &(Point2, Point2, Point2)| {
            let out = |at: i64, low: i64, high: i64| (low - at).max(at - high).max(0) as f64;
            out(middle.x, low.x, high.x).powi(2) + out(middle.y, low.y, high.y).powi(2)
        };
        let from_middle = |&(low, high, _): &(Point2, Point2, Point2)| {
            let (x, y) = ((low.x + high.x) / 2, (low.y + high.y) / 2);
            ((x - middle.x) as f64).powi(2) + ((y - middle.y) as f64).powi(2)
        };
        (self.copies.iter().enumerate())
            .min_by(|(_, a), (_, b)| {
                (gap(a).total_cmp(&gap(b))).then(from_middle(a).total_cmp(&from_middle(b)))
            })
            .map_or(0, |(at, _)| at)
    }
}

/// The material of a print, for its plate and for each copy, support and
/// piece on it: of `path`, read from the G-code of `sliced`, or of a file
/// alone, of which only the plate is told.
pub fn of_print(
    sliced: Option<&Sliced>,
    path: &Toolpath,
    settings: &Settings,
) -> Result<Vec<Laid>, ClipError> {
    let list = |key: &str| settings.floats(key).ok().flatten().unwrap_or_default();
    let (diameters, densities) = (list("filament_diameter"), list("filament_density"));
    let of = |list: &[Option<f64>], filament: u8, usual: f64| {
        let slot = usize::from(filament).saturating_sub(1);
        (list.get(slot).copied().flatten())
            .filter(|own| *own > 0.0)
            .unwrap_or(usual)
    };
    let owners = sliced.map(Owners::of).transpose()?;
    let mut all = std::collections::BTreeMap::<Of, Laid>::new();
    let mut from: Option<[f32; 3]> = None;
    for (step, laid) in path.moves.iter().zip(&path.laid) {
        let from = from.replace(step.to).unwrap_or(step.to).map(f64::from);
        // Skirt, prime tower and custom G-code are of no object.
        let of_none = matches!(
            step.feature,
            Feature::None | Feature::Custom | Feature::Skirt | Feature::PrimeTower
        );
        if step.kind != MoveKind::Extrude || *laid <= 0.0 || of_none {
            continue;
        }
        let to = step.to.map(f64::from);
        // The middle of the line is half its height under the nozzle.
        let half = f64::from(step.height) / 2.0;
        let lower = |[x, y, z]: V| [x, y, z - half];
        let radius = of(&diameters, step.filament, 1.75) / 2.0;
        let volume = f64::from(*laid) * std::f64::consts::PI * radius * radius;
        let density = of(&densities, step.filament, USUAL_DENSITY);
        let sum = Sum::line(lower(from), lower(to), volume, density);
        let [low, high] = around([lower(from), lower(to)]);
        let reach = [
            [low[0], low[1], low[2] - half],
            [high[0], high[1], high[2] + half],
        ];
        let mut give = |of: Of, assembly: bool| {
            let own = all.entry(of).or_insert_with(|| Laid {
                of,
                assembly,
                up_to: vec![Sum::default(); path.layers.len()],
                reach,
            });
            if let Some(layer) = own.up_to.get_mut(step.layer as usize) {
                layer.add(&sum);
            }
            own.reach = around([own.reach[0], own.reach[1], reach[0], reach[1]]);
        };
        give(Of::Plate, false);
        let (Some(owners), false) = (&owners, step.feature == Feature::Brim) else {
            continue;
        };
        let middle = Point2 {
            x: scaled((from[0] + to[0]) / 2.0),
            y: scaled((from[1] + to[1]) / 2.0),
        };
        let support = matches!(
            step.feature,
            Feature::Support | Feature::SupportInterface | Feature::SupportTransition
        );
        if support {
            give(Of::Support(owners.support(middle)), false);
            continue;
        }
        let (copy, piece) = owners.part(middle, (from[2] + to[2]) / 2.0);
        give(Of::Object(copy), owners.assembly.get(copy) == Some(&true));
        if let Some(piece) = piece {
            give(Of::Piece(copy, piece), false);
        }
    }
    let mut all: Vec<Laid> = all.into_values().collect();
    for laid in &mut all {
        let mut so_far = Sum::default();
        for layer in &mut laid.up_to {
            so_far.add(layer);
            *layer = so_far;
        }
    }
    Ok(all)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f64, b: f64, by: f64) {
        assert!((a - b).abs() <= by, "{a} is not {b}");
    }

    fn all_near(a: V, b: V, by: f64) {
        (0..3).for_each(|i| near(a[i], b[i], by));
    }

    /// A block from one corner to the other.
    fn block(low: [f32; 3], high: [f32; 3]) -> Mesh {
        Mesh::from_triangle_soup(edge_mesh::primitives::cuboid(low, high))
    }

    #[test]
    fn a_block_weighs_and_turns_as_the_book_says() {
        let sum = of_mesh(&block([10.0, 20.0, 0.0], [30.0, 50.0, 10.0]), 1.25);
        near(sum.volume, 6000.0, 1e-6);
        near(sum.mass, 7500.0, 1e-6);
        all_near(sum.centre(), [20.0, 35.0, 5.0], 1e-9);
        // m (b² + c²) / 12, in g·mm².
        let m = 7.5 / 12.0;
        all_near(sum.inertia(), [m * 1000.0, m * 500.0, m * 1300.0], 1e-6);
    }

    #[test]
    fn a_solid_moved_turned_and_scaled_is_summed_as_it_then_is() {
        let mesh = block([1.0, 2.0, 3.0], [4.0, 9.0, 5.0]);
        let (sin, cos) = 0.5_f64.sin_cos();
        let by = Transform {
            rows: [
                [2.0 * cos, 2.0 * sin, 0.0],
                [-sin, cos, 0.0],
                [0.0, 0.0, 1.5],
                [100.0, -40.0, 7.0],
            ],
        };
        let mut there = Mesh::default();
        there.append(&mesh, &by);
        let (one, other) = (of_mesh(&mesh, 1.2).placed(&by), of_mesh(&there, 1.2));
        near(one.mass, other.mass, 1e-2);
        all_near(one.centre(), other.centre(), 1e-4);
        all_near(one.inertia(), other.inertia(), 1e-2);
    }

    #[test]
    fn where_two_parts_overlap_the_later_one_prints() {
        let parts = [
            (block([0.0, 0.0, 0.0], [20.0, 10.0, 10.0]), 1.0),
            (block([10.0, 0.0, 0.0], [30.0, 10.0, 10.0]), 2.0),
        ];
        let pieces = of_parts(&parts, &[], 100).unwrap();
        assert_eq!(pieces.len(), 1);
        let sum = pieces[0].sum;
        near(sum.volume, 3000.0, 1e-3);
        near(sum.mass, 1000.0 + 4000.0, 1e-3);
        near(sum.centre()[0], (5.0 + 4.0 * 20.0) / 5.0, 1e-5);
        let [low, high] = pieces[0].reach(&Transform::translation([0.0, 0.0, 1.0]));
        all_near(low, [0.0, 0.0, 1.0], 1e-5);
        all_near(high, [30.0, 10.0, 11.0], 1e-5);
    }

    #[test]
    fn what_a_cut_leaves_apart_is_in_pieces() {
        let parts = [(block([0.0, 0.0, 0.0], [30.0, 10.0, 10.0]), 1.0)];
        let gone = [block([10.0, -1.0, -1.0], [15.0, 11.0, 11.0])];
        let pieces = of_parts(&parts, &gone, 50).unwrap();
        let mut sizes: Vec<(f64, f64)> = (pieces.iter())
            .map(|piece| (piece.sum.volume, piece.sum.centre()[0]))
            .collect();
        sizes.sort_by(|a, b| a.1.total_cmp(&b.1));
        assert_eq!(sizes.len(), 2);
        near(sizes[0].0, 1000.0, 1e-3);
        near(sizes[0].1, 5.0, 1e-5);
        near(sizes[1].0, 1500.0, 1e-3);
        near(sizes[1].1, 22.5, 1e-5);
    }

    #[test]
    fn a_line_is_spread_along_itself() {
        let sum = Sum::line([0.0, 0.0, 1.0], [12.0, 0.0, 1.0], 10.0, 1.2);
        near(sum.mass, 12.0, 1e-9);
        all_near(sum.centre(), [6.0, 0.0, 1.0], 1e-9);
        // m l² / 12 about the two axes across it.
        let turned = 0.012 * 144.0 / 12.0;
        all_near(sum.inertia(), [0.0, turned, turned], 1e-9);
    }
}
