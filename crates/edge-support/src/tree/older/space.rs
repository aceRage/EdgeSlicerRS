//! Where a branch of an older style may be (TreeSupport.cpp
//! `TreeSupportData`): on each layer the area too near the part for a
//! branch of a radius, and the area from which one could no longer get
//! past the part on its way down.

use std::collections::HashMap;
use std::sync::{Arc, RwLock};

use edge_clip::Join;
use edge_geom::{Coord, ExPolygon, Point2, scaled};

use super::super::geometry::{Polys, UNIT, contains, grown, simplify, union};
use crate::SupportError;

/// `g_config_tree_support_collision_resolution`, in mm: radii are rounded
/// up to a multiple of it, outlines simplified by it.
pub(super) const RESOLUTION: f64 = 0.2;
const EPSILON: f64 = 1e-4;

/// By a radius, in steps of [`RESOLUTION`], and a layer.
type Cache = RwLock<HashMap<(Coord, usize), Arc<Polys>>>;

pub(super) struct Space {
    /// Each layer's outline, simplified.
    pub outlines: Vec<Polys>,
    /// What of the part is on a layer or anywhere below it.
    pub below: Vec<Polys>,
    /// How far a branch may lean over each layer, in mm.
    lean: Vec<f64>,
    xy_distance: f64,
    /// What walls under overhangs take, with a gap to it: nothing rests on
    /// it.
    walls: Vec<Polys>,
    collisions: Cache,
    avoidances: Cache,
}

impl Space {
    pub fn new(
        slices: &[&[ExPolygon]],
        lean: Vec<f64>,
        xy_distance: f64,
    ) -> Result<Self, SupportError> {
        use rayon::prelude::*;
        let outlines: Vec<Polys> = (slices.par_iter())
            .map(|layer| simplified(layer, scaled(RESOLUTION)))
            .collect::<Result<_, _>>()?;
        let mut below: Vec<Polys> = Vec::with_capacity(outlines.len());
        for layer in &outlines {
            let mut all = below.last().cloned().unwrap_or_default();
            all.extend(layer.iter().cloned());
            below.push(union(&all)?);
        }
        Ok(Self {
            outlines,
            below,
            lean,
            xy_distance,
            walls: Vec::new(),
            collisions: Cache::default(),
            avoidances: Cache::default(),
        })
    }

    /// The same with what walls take on each layer in the way of branches
    /// (`m_fin_wall_obstacles`).
    pub fn round_walls(self, walls: Vec<Polys>) -> Self {
        Self { walls, ..self }
    }

    /// `ceil_radius`.
    fn step(radius: f64) -> f64 {
        let whole = (radius / RESOLUTION).floor() * RESOLUTION;
        let rest = radius - whole;
        if rest > EPSILON {
            radius + RESOLUTION - rest
        } else {
            radius
        }
    }

    fn cached(
        cache: &Cache,
        key: (Coord, usize),
        make: impl FnOnce() -> Result<Polys, SupportError>,
    ) -> Result<Arc<Polys>, SupportError> {
        if let Some(found) = cache.read().ok().and_then(|cache| cache.get(&key).cloned()) {
            return Ok(found);
        }
        let made = Arc::new(make()?);
        // Two threads may both have made it, the same: the first is kept.
        Ok(match cache.write() {
            Ok(mut cache) => Arc::clone(cache.entry(key).or_insert(made)),
            Err(_) => made,
        })
    }

    /// `get_collision`: where the middle of a branch would have it nearer
    /// the part than the set distance.
    pub fn collision(&self, radius: f64, layer: usize) -> Result<Arc<Polys>, SupportError> {
        let radius = Self::step(radius);
        Self::cached(&self.collisions, (scaled(radius), layer), || {
            let mut near = grown(
                &self.outlines[layer],
                radius + self.xy_distance,
                Join::MITER,
            )?;
            if let Some(walls) = self.walls.get(layer).filter(|walls| !walls.is_empty()) {
                near.extend(grown(walls, radius, Join::MITER)?);
                near = union(&near)?;
            }
            simplified(&near, scaled(RESOLUTION))
        })
    }

    /// `get_avoidance`: where a branch leaning as far as it may on every
    /// layer below would still run into the part.
    pub fn avoidance(&self, radius: f64, layer: usize) -> Result<Arc<Polys>, SupportError> {
        let step = Self::step(radius);
        let key = scaled(step);
        // From the highest layer below that is there already, upwards.
        let known = (0..=layer).rev().find_map(|at| {
            let cache = self.avoidances.read().ok()?;
            cache.get(&(key, at)).cloned().map(|found| (at, found))
        });
        let (mut at, mut found) = match known {
            Some((at, found)) => (at + 1, found),
            None => (0, Arc::new(Polys::new())),
        };
        while at <= layer {
            let under = Arc::clone(&found);
            found = Self::cached(&self.avoidances, (key, at), || {
                let mut all = if at == 0 {
                    Polys::new()
                } else {
                    grown(&under, -self.lean[at - 1], Join::MITER)?
                };
                all.extend(self.collision(step, at)?.iter().cloned());
                union(&all)
            })?;
            at += 1;
        }
        Ok(found)
    }
}

/// Simplifies each region by itself and unites its rings again
/// (`ExPolygon::simplify`): a ring then starts at another of its points,
/// which the next simplifying goes by.
pub(super) fn simplified(regions: &[ExPolygon], within: Coord) -> Result<Polys, SupportError> {
    let mut out = Polys::new();
    for region in regions {
        out.extend(union(&simplify(std::slice::from_ref(region), within)?)?);
    }
    Ok(out)
}

/// How far apart two points are, in mm.
pub(super) fn apart(a: Point2, b: Point2) -> f64 {
    length(Point2 {
        x: b.x - a.x,
        y: b.y - a.y,
    })
}

/// The same squared, in mm², worked out as the reference does where it
/// compares distances (`vsize2_with_unscale`): two tips are often just a
/// step apart, and a root taken in between tips the balance.
pub(super) fn apart2(a: Point2, b: Point2) -> f64 {
    let (x, y) = ((b.x - a.x) as f64 * UNIT, (b.y - a.y) as f64 * UNIT);
    x * x + y * y
}

/// A direction's length, in mm.
pub(super) fn length(of: Point2) -> f64 {
    let (x, y) = (of.x as f64 * UNIT, of.y as f64 * UNIT);
    (x * x + y * y).sqrt()
}

/// `to` steps of a direction, `to` in mm; one with next to no length stays
/// as it is (`normal`).
pub(super) fn along(direction: Point2, to: f64) -> Point2 {
    let length = length(direction) / UNIT;
    if length < EPSILON / UNIT {
        return direction;
    }
    let by = to / UNIT / length;
    Point2 {
        x: (direction.x as f64 * by).round() as Coord,
        y: (direction.y as f64 * by).round() as Coord,
    }
}

/// The nearest point of some outlines, `from` itself where there are none.
/// Not as the reference's `projection_onto`, which gives the origin then.
pub(super) fn onto(regions: &[ExPolygon], from: Point2) -> Point2 {
    let square = |to: Point2| {
        let (x, y) = ((to.x - from.x) as f64, (to.y - from.y) as f64);
        x * x + y * y
    };
    let foot = |a: Point2, b: Point2| {
        let (x, y) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
        let part = ((b.x - from.x) as f64 * x + (b.y - from.y) as f64 * y) / (x * x + y * y);
        if (0.0..=1.0).contains(&part) {
            let between = |a: Coord, b: Coord| (part * a as f64 + (1.0 - part) * b as f64) as Coord;
            Point2 {
                x: between(a.x, b.x),
                y: between(a.y, b.y),
            }
        } else if a == b || square(a) < square(b) {
            a
        } else {
            b
        }
    };
    let mut best: Option<(f64, Point2)> = None;
    for ring in regions.iter().flat_map(ExPolygon::rings) {
        let Some(&first) = ring.points.first() else {
            continue;
        };
        let mut near = (square(first).sqrt(), first);
        for at in 0..ring.points.len() {
            let to = foot(ring.points[at], ring.points[(at + 1) % ring.points.len()]);
            let far = square(to).sqrt();
            if far < near.0 {
                near = (far, to);
            }
        }
        if best.is_none_or(|(least, _)| square(near.1) < least) {
            best = Some((square(near.1), near.1));
        }
    }
    best.map_or(from, |(_, to)| to)
}

/// Whether a point is in some regions or on their outlines
/// (`is_inside_ex`).
pub(super) fn within(regions: &[ExPolygon], point: Point2) -> bool {
    contains(regions, point) || regions.iter().any(|region| on_outline(region, point))
}

fn on_outline(region: &ExPolygon, point: Point2) -> bool {
    region.rings().any(|ring| {
        (0..ring.points.len()).any(|at| {
            let (a, b) = (ring.points[at], ring.points[(at + 1) % ring.points.len()]);
            point.x >= a.x.min(b.x)
                && point.x <= a.x.max(b.x)
                && point.y >= a.y.min(b.y)
                && point.y <= a.y.max(b.y)
                && i128::from(b.x - a.x) * i128::from(point.y - a.y)
                    == i128::from(b.y - a.y) * i128::from(point.x - a.x)
        })
    })
}

/// Moves a point out of some regions, to `distance` from them, by no more
/// than `most`, both in mm; whether it is out of them then
/// (`move_out_expolys`).
pub(super) fn move_out(
    regions: &[ExPolygon],
    from: &mut Point2,
    distance: f64,
    most: f64,
) -> Result<bool, SupportError> {
    let grown = union(&grown(regions, distance, Join::MITER)?)?;
    if !within(&grown, *from) {
        return Ok(true);
    }
    let mut to = onto(&grown, *from);
    let outward = Point2 {
        x: to.x - from.x,
        y: to.y - from.y,
    };
    let step = along(outward, most);
    let furthest = Point2 {
        x: from.x + step.x,
        y: from.y + step.y,
    };
    if length(outward) > most {
        to = furthest;
    }
    if !within(regions, *from) {
        *from = to;
        return Ok(true);
    }
    if within(regions, furthest) {
        return Ok(false);
    }
    *from = furthest;
    Ok(true)
}
