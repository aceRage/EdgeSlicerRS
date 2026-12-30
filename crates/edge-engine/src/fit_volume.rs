//! "Scale to build volume" (ScaleToVolume.hpp, Selection.cpp
//! `scale_to_fit_print_volume`, ScaleToVolumeDialog.cpp): what is selected
//! made as large as its plate takes, less the gaps asked for.
//!
//! **Differs** from the reference where that goes wrong: the bed fitted to
//! is the one of the plate the copies stand on (there always the first
//! plate's), and on a round bed the height is that of the whole selection
//! (there of its tallest single part, so that parts standing on each other
//! come out too high).

use edge_geom::{Point2, convex_hull, unscaled};
use edge_mesh::Transform;

use super::{Bed, BedEdge, Model, refused};
use crate::Failure;

/// The most a gap can be (`GAP_MAX`), in mm.
pub const GAP_MOST: f64 = 50.0;

/// A hundredth of a mm on every side, so that rounding does not put what
/// just fits outside.
const SLACK: f64 = 0.01;

/// What the window asks (`scale_to_volume::Settings`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FitVolume {
    /// One factor for all three axes, else one for each.
    pub uniform: bool,
    /// Kept from every edge of the bed, in mm.
    pub edge: f64,
    /// Kept below the greatest height, in mm.
    pub top: f64,
    /// Put in the middle of the bed, else moved only as far as brings it
    /// back within its edges.
    pub centre: bool,
}

impl Default for FitVolume {
    fn default() -> Self {
        Self {
            uniform: true,
            edge: 0.0,
            top: 0.0,
            centre: true,
        }
    }
}

/// What a selection is scaled into: a bed that is a box or round, and how
/// high the printer goes.
#[derive(Clone, Debug)]
pub struct BuildVolume {
    bed: Bed,
    /// The middle and radius of a round bed.
    round: Option<([f64; 2], f64)>,
    height: f64,
}

impl BuildVolume {
    /// None for a bed that is neither a box nor round
    /// (`can_scale_to_print_volume`), or without a height.
    pub fn of(bed: Bed, edge: Option<&BedEdge>, height: f64) -> Option<Self> {
        let round = match edge {
            None => None,
            Some(BedEdge::Round { middle, radius }) => Some((*middle, *radius)),
            Some(BedEdge::Cornered(_)) => return None,
        };
        (height > 0.0).then_some(Self { bed, round, height })
    }

    pub fn is_round(&self) -> bool {
        self.round.is_some()
    }

    /// Width, depth and height, before the gaps.
    pub fn size(&self) -> [f64; 3] {
        let (width, depth) = match self.round {
            Some((_, radius)) => (2.0 * radius, 2.0 * radius),
            None => self.bed.size(),
        };
        [width, depth, self.height]
    }

    /// Whether the gaps leave nothing to scale into (`target_degenerate`).
    pub fn is_eaten_by(&self, fit: &FitVolume) -> bool {
        usable(self.size(), fit).iter().any(|size| *size <= 0.0)
    }
}

/// `usable_size`: X and Y lose the edge gap on both sides, Z the top gap.
fn usable([width, depth, height]: [f64; 3], fit: &FitVolume) -> [f64; 3] {
    [
        width - 2.0 * fit.edge,
        depth - 2.0 * fit.edge,
        height - fit.top,
    ]
}

/// The least move that brings `low..high` within `from..to`
/// (`clamp_translation`); what is too large ends at the low side.
fn back_within(low: f64, high: f64, from: f64, to: f64) -> f64 {
    let by = if high > to { to - high } else { 0.0 };
    if low + by < from { from - low } else { by }
}

/// The least move that brings a circle back into a round bed's
/// (`clamp_translation_circle`).
fn back_within_round(at: [f64; 2], radius: f64, middle: [f64; 2], room: f64) -> [f64; 2] {
    let free = room - radius;
    let away = [at[0] - middle[0], at[1] - middle[1]];
    let far = away[0].hypot(away[1]);
    if free <= 0.0 || far <= free {
        return [0.0; 2];
    }
    away.map(|part| part * (free / far - 1.0))
}

/// The smallest circle round some points: its middle and radius. Only their
/// hull counts; the points are taken in its order, so that the same points
/// always give the same circle.
fn circle_round(points: impl IntoIterator<Item = [f64; 2]>) -> Option<([f64; 2], f64)> {
    let hull = convex_hull((points.into_iter()).map(|at| Point2::from_mm(at[0], at[1])));
    let on: Vec<[f64; 2]> = (hull.points.iter())
        .map(|at| [unscaled(at.x), unscaled(at.y)])
        .collect();
    let distance = |a: [f64; 2], b: [f64; 2]| (a[0] - b[0]).hypot(a[1] - b[1]);
    let holds = |(middle, radius): ([f64; 2], f64), at| distance(middle, at) <= radius + 1e-9;
    let across = |a: [f64; 2], b: [f64; 2]| {
        let middle = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
        (middle, distance(middle, a).max(distance(middle, b)))
    };
    let mut best = (*on.first()?, 0.0);
    for i in 1..on.len() {
        if holds(best, on[i]) {
            continue;
        }
        best = (on[i], 0.0);
        for j in 0..i {
            if holds(best, on[j]) {
                continue;
            }
            best = across(on[i], on[j]);
            for k in 0..j {
                if !holds(best, on[k])
                    && let Some(through) = through(on[i], on[j], on[k])
                {
                    best = through;
                }
            }
        }
    }
    Some(best)
}

/// The circle through three points; none where they are in a line.
fn through(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> Option<([f64; 2], f64)> {
    let (bx, by) = (b[0] - a[0], b[1] - a[1]);
    let (cx, cy) = (c[0] - a[0], c[1] - a[1]);
    let twice = 2.0 * (bx * cy - by * cx);
    if twice.abs() < 1e-12 {
        return None;
    }
    let (bb, cc) = (bx * bx + by * by, cx * cx + cy * cy);
    let (x, y) = ((cy * bb - by * cc) / twice, (bx * cc - cx * bb) / twice);
    Some(([a[0] + x, a[1] + y], x.hypot(y)))
}

impl Model {
    /// Scales copies together, about the middle of what is printed of them,
    /// to fill `volume` on the plate they stand on (`shown` where that is
    /// not one plate), and stands them on the bed. Says whether anything
    /// changed.
    pub fn scale_to_volume(
        &mut self,
        copies: &[u64],
        volume: &BuildVolume,
        shown: Option<u32>,
        fit: &FitVolume,
    ) -> Result<bool, Failure> {
        for copy in copies {
            let (object, _) = self.copy_at(*copy)?;
            if self.objects[object].is_cut() {
                return Err(refused("a part of a cut object is not scaled"));
            }
        }
        if volume.is_eaten_by(fit) {
            return Err(refused(
                "The gaps leave no room to scale into. Reduce them.",
            ));
        }
        let bed = Some(&volume.bed);
        self.settle(bed);
        let placed: Vec<(u64, Transform)> = (copies.iter())
            .filter_map(|copy| Some((*copy, self.in_scene(bed, *copy)?.0)))
            .collect();
        let mut low = [f64::INFINITY; 3];
        let mut high = [f64::NEG_INFINITY; 3];
        let mut flat: Vec<[f64; 2]> = Vec::new();
        for (copy, scene) in &placed {
            let (object, _) = self.copy_at(*copy)?;
            for part in self.objects[object].shape.printed() {
                let to = part.transform.then(scene);
                for vertex in &part.mesh.vertices {
                    let at = to.apply(vertex.map(f64::from));
                    for axis in 0..3 {
                        low[axis] = low[axis].min(at[axis]);
                        high[axis] = high[axis].max(at[axis]);
                    }
                    if volume.is_round() {
                        flat.push([at[0], at[1]]);
                    }
                }
            }
        }
        let size: [f64; 3] = std::array::from_fn(|axis| high[axis] - low[axis]);
        if !size.iter().all(|size| size.is_finite() && *size > 0.0) {
            return Err(refused("there is nothing of a size to scale"));
        }
        let about: [f64; 3] = std::array::from_fn(|axis| (low[axis] + high[axis]) / 2.0);

        let mut plates = placed.iter().map(|(copy, _)| self.plate_of(*copy));
        let first = plates.next().flatten();
        let same = plates.all(|plate| plate == first);
        let plate = first
            .filter(|_| same)
            .or_else(|| shown.and_then(|id| self.plate_index(id)))
            .unwrap_or(0);
        let (x, y) = volume.bed.origin(plate, self.plates.len());

        let round = match volume.round {
            Some((middle, radius)) => {
                let circle = circle_round(flat).ok_or_else(|| refused("there is nothing there"))?;
                Some(([middle[0] + x, middle[1] + y], radius - fit.edge, circle))
            }
            None => None,
        };
        // The room for each axis: a round bed has none of its own, so it is
        // the square within it (`inscribed_square_volume_size`).
        let mut room = usable(volume.size(), fit);
        if let Some((_, radius, _)) = round {
            room[0] = radius * std::f64::consts::SQRT_2;
            room[1] = room[0];
        }
        let mut by: [f64; 3] = std::array::from_fn(|axis| room[axis] / (size[axis] + 2.0 * SLACK));
        if fit.uniform {
            let least = match round {
                // `circle_factor`.
                Some((_, radius, (_, own))) => (radius / (own + SLACK)).min(by[2]),
                None => by[0].min(by[1]).min(by[2]),
            };
            by = [least; 3];
        }

        // Where it stands once scaled, and from there onto the bed's middle
        // or back within its edges.
        let half: [f64; 3] = std::array::from_fn(|axis| size[axis] / 2.0 * by[axis]);
        let over = match round {
            Some((middle, radius, (at, own))) => {
                let (at, own) = if fit.uniform {
                    let moved = |axis: usize| about[axis] + by[0] * (at[axis] - about[axis]);
                    ([moved(0), moved(1)], by[0] * (own + SLACK))
                } else {
                    ([about[0], about[1]], half[0].hypot(half[1]))
                };
                match fit.centre {
                    true => [middle[0] - at[0], middle[1] - at[1]],
                    false => back_within_round(at, own, middle, radius),
                }
            }
            None => {
                let (min, max) = (volume.bed.min, volume.bed.max);
                let origin = [x, y];
                std::array::from_fn(|axis| {
                    let (from, to) = (min[axis] + origin[axis], max[axis] + origin[axis]);
                    match fit.centre {
                        true => (from + to) / 2.0 - about[axis],
                        false => back_within(
                            about[axis] - half[axis],
                            about[axis] + half[axis],
                            from + fit.edge,
                            to - fit.edge,
                        ),
                    }
                })
            }
        };
        let up = half[2] - about[2];
        let mut change = Transform::IDENTITY;
        for (axis, move_by) in [over[0], over[1], up].into_iter().enumerate() {
            change.rows[axis][axis] = by[axis];
            change.rows[3][axis] = about[axis] * (1.0 - by[axis]) + move_by;
        }
        let same = (change.rows.iter().flatten())
            .zip(Transform::IDENTITY.rows.iter().flatten())
            .all(|(now, was)| (now - was).abs() < 1e-9);
        if same {
            return Ok(false);
        }
        let to: Vec<(u64, Transform)> = (placed.into_iter())
            .map(|(copy, scene)| (copy, scene.then(&change)))
            .collect();
        self.set_transforms(bed, &to)?;
        Ok(true)
    }
}
