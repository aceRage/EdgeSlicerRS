//! A picture laid on one part: the colour it asks for at a place of its
//! surface, and a line cut into the filaments that come nearest
//! (ImageFill.cpp `image_fill_project`, `image_fill_sample_segment`,
//! `image_fill_dither_segment`; ImageRowWalls.cpp `WallCutter`).

use std::sync::Arc;

use edge_geom::{Point2, unscaled};

use super::params::{Faces, Gradient, Params, Projection, Rgb};
use super::png::Pixels;

/// How far a surface has to be turned to where a picture comes from to have
/// it: the cosine between the two (`IMAGE_FILL_FACING_EPS`).
const FACING: f32 = 1e-4;

/// Rows of a turn, a scale and a move.
pub(crate) type Matrix = [[f64; 4]; 3];

/// A picture where it lies on a part.
#[derive(Clone, Debug)]
pub(crate) struct Laid {
    pub(crate) params: Params,
    pub(crate) pixels: Option<Arc<Pixels>>,
    /// The corners of the box it is stretched over.
    pub(crate) low: [f64; 3],
    pub(crate) high: [f64; 3],
    /// From the plate to where that box was taken, and back.
    from_plate: Matrix,
    to_plate: Matrix,
}

/// The way back from a matrix, none where it flattens what it is given.
pub(crate) fn inverse(of: &Matrix) -> Option<Matrix> {
    let at = |row: usize, column: usize| of[row % 3][column % 3];
    let minor = |row: usize, column: usize| {
        at(row + 1, column + 1) * at(row + 2, column + 2)
            - at(row + 1, column + 2) * at(row + 2, column + 1)
    };
    let whole: f64 = (0..3).map(|column| at(0, column) * minor(0, column)).sum();
    if !whole.is_finite() || whole.abs() < 1e-12 {
        return None;
    }
    let mut back: Matrix = std::array::from_fn(|row| {
        std::array::from_fn(|column| match column {
            3 => 0.0,
            _ => minor(column, row) / whole,
        })
    });
    for row in &mut back {
        row[3] = -(0..3)
            .map(|column| row[column] * of[column][3])
            .sum::<f64>();
    }
    Some(back)
}

/// `outer` after `inner`.
pub(crate) fn after(outer: &Matrix, inner: &Matrix) -> Matrix {
    std::array::from_fn(|row| {
        std::array::from_fn(|column| {
            let moved = if column == 3 { outer[row][3] } else { 0.0 };
            moved
                + (0..3)
                    .map(|at| outer[row][at] * inner[at][column])
                    .sum::<f64>()
        })
    })
}

fn through(matrix: &Matrix, [x, y, z]: [f64; 3]) -> [f64; 3] {
    matrix.map(|row| row[0] * x + row[1] * y + row[2] * z + row[3])
}

fn length(of: [f32; 3]) -> f32 {
    of.iter().map(|along| along * along).sum::<f32>().sqrt()
}

/// The two axes across `axis`, in order.
fn across(axis: usize) -> (usize, usize) {
    (usize::from(axis == 0), if axis == 2 { 1 } else { 2 })
}

impl Gradient {
    fn at(&self, u: f32, v: f32) -> Rgb {
        let along = match self.direction {
            0 => u,
            1 => v,
            // From the middle to the corners of the square.
            _ => ((u - 0.5).powi(2) + (v - 0.5).powi(2)).sqrt() / 0.707_106_77,
        }
        .clamp(0.0, 1.0);
        let [a, b, c] = self.stops;
        let (from, to, share) = match self.three {
            true if along > 0.5 => (b, c, (along - 0.5) * 2.0),
            true => (a, b, along * 2.0),
            false => (a, b, along),
        };
        std::array::from_fn(|channel| from[channel] + (to[channel] - from[channel]) * share)
    }
}

impl Laid {
    /// `to_plate` takes the part's own mesh to where it stands on the plate,
    /// `low` and `high` are that mesh's corners. `placed` is the line of the
    /// part itself: where it has a box, the picture lies as it was laid on it
    /// (a part cut since keeps its piece of the picture). None where the part
    /// is flat.
    pub(crate) fn new(
        params: Params,
        pixels: Option<Arc<Pixels>>,
        placed: Option<&Params>,
        (low, high): ([f64; 3], [f64; 3]),
        to_plate: &Matrix,
    ) -> Option<Self> {
        let own = placed.filter(|own| own.area.is_some()).unwrap_or(&params);
        let (low, high) = match own.area {
            Some(area) => (
                std::array::from_fn(|axis| area[axis].min(area[axis + 3])),
                std::array::from_fn(|axis| area[axis].max(area[axis + 3])),
            ),
            None => (low, high),
        };
        let back = inverse(to_plate)?;
        let from_plate = match &own.frame {
            Some(frame) => after(frame, &back),
            None => back,
        };
        let to_plate = inverse(&from_plate)?;
        Some(Self {
            params,
            pixels,
            low,
            high,
            from_plate,
            to_plate,
        })
    }

    /// How far apart two places of the plate are. Where the part stands in its
    /// own size it is told on the mesh and in single precision, as the
    /// reference does: which of two stretches as short as each other goes
    /// first in [`runs`] hangs on the last digit.
    pub(crate) fn between(&self, a: [f64; 3], b: [f64; 3]) -> f64 {
        let on_plate = (0..3).map(|c| (a[c] - b[c]).powi(2)).sum::<f64>().sqrt();
        let (a, b) = (self.there(a), self.there(b));
        let long = f64::from((0..3).map(|c| (b[c] - a[c]).powi(2)).sum::<f32>().sqrt());
        if (long - on_plate).abs() < 1e-4 {
            long
        } else {
            on_plate
        }
    }

    fn there(&self, at: [f64; 3]) -> [f32; 3] {
        through(&self.from_plate, at).map(|along| along as f32)
    }

    /// Which way a surface faces there that faces `way` on the plate. It
    /// stays square to the surface when a part is scaled more one way than
    /// another; the reference turns it as it turns a place.
    pub(crate) fn way(&self, way: [f64; 3]) -> [f32; 3] {
        let turned: [f64; 3] =
            std::array::from_fn(|axis| (0..3).map(|row| self.to_plate[row][axis] * way[row]).sum());
        let long = turned.iter().map(|along| along * along).sum::<f64>().sqrt();
        turned.map(|along| {
            if long > 1e-9 {
                (along / long) as f32
            } else {
                0.0
            }
        })
    }

    /// Whether it lands on a surface that faces `way` at a place, both on the
    /// plate (`image_fill_face_is_painted`).
    pub(crate) fn lands(&self, at: [f64; 3], way: [f64; 3]) -> bool {
        self.lands_there(self.there(at), self.way(way))
    }

    fn lands_there(&self, at: [f32; 3], way: [f32; 3]) -> bool {
        let own = &self.params;
        if own.faces == Faces::All || matches!(own.projection, Projection::MeshUv | Projection::Box)
        {
            return true;
        }
        let mut from = [0.0f32; 3];
        if own.projection == Projection::Cylindrical {
            for axis in <[usize; 2]>::from(across(own.axis)) {
                from[axis] = at[axis] - ((self.low[axis] + self.high[axis]) * 0.5) as f32;
            }
        } else {
            from[own.axis] = 1.0;
        }
        let long = length(from) * length(way);
        if long <= 0.0 {
            return false;
        }
        let sign = if own.from_below { -1.0 } else { 1.0 };
        let facing = sign * (0..3).map(|axis| from[axis] * way[axis]).sum::<f32>() / long;
        match own.faces {
            Faces::Through => facing.abs() > FACING,
            _ => facing > FACING,
        }
    }

    /// The colour asked for at a place of a surface that faces `way`, both on
    /// the plate; none where the picture does not reach.
    pub(crate) fn colour(&self, at: [f64; 3], way: [f64; 3]) -> Option<Rgb> {
        let (u, v) = self.place(self.there(at), self.way(way))?;
        match (&self.pixels, &self.params.gradient) {
            (Some(pixels), _) => Some(pixels.at(u, v)),
            (None, Some(gradient)) => Some(gradient.at(u, v)),
            (None, None) => None,
        }
    }

    /// Where in the picture a place is, across and up
    /// (`image_fill_project`).
    fn place(&self, at: [f32; 3], way: [f32; 3]) -> Option<(f32, f32)> {
        let own = &self.params;
        let share = |axis: usize| {
            let size = self.high[axis] - self.low[axis];
            match size > 0.0 {
                true => ((f64::from(at[axis]) - self.low[axis]) / size).clamp(0.0, 1.0) as f32,
                false => 0.5,
            }
        };
        let (u, v) = match own.projection {
            Projection::Planar => {
                let (one, other) = across(own.axis);
                (share(one), share(other))
            }
            Projection::Cylindrical => {
                let (one, other) = across(own.axis);
                let off =
                    |axis: usize| f64::from(at[axis]) - (self.low[axis] + self.high[axis]) * 0.5;
                let (x, y) = (off(one), off(other));
                // On the axis itself there is no way round.
                if x * x + y * y < 1e-12 {
                    return None;
                }
                let round = (y.atan2(x) / std::f64::consts::TAU + 0.5) as f32;
                (
                    if round >= 1.0 { round - 1.0 } else { round },
                    share(own.axis),
                )
            }
            Projection::Box => {
                let face = (0..3).fold(0, |best, axis| {
                    if way[axis].abs() > way[best].abs() {
                        axis
                    } else {
                        best
                    }
                });
                if way[face] == 0.0 {
                    return None;
                }
                let up = if face == 2 { 1 } else { 2 };
                let u = share(3 - face - up);
                // The three seen from behind.
                let behind = (way[face] < 0.0) != (face == 1);
                (
                    if own.box_mirror && behind { 1.0 - u } else { u },
                    share(up),
                )
            }
            Projection::MeshUv => return None,
        };
        let (u, v) = self.moved(u, v)?;
        Some((
            if own.flip_u { 1.0 - u } else { u },
            if own.flip_v { 1.0 - v } else { v },
        ))
    }

    /// Moved, turned, scaled and tiled as asked; none beside the picture
    /// (`image_fill_place_uv`).
    fn moved(&self, u: f32, v: f32) -> Option<(f32, f32)> {
        let own = &self.params;
        if own.offset == [0.0; 2] && own.scale == [1.0; 2] && own.turned == 0.0 && !own.tile {
            return Some((u, v));
        }
        let mut x = f64::from(u) - 0.5 - f64::from(own.offset[0]);
        let mut y = f64::from(v) - 0.5 - f64::from(own.offset[1]);
        if own.turned != 0.0 {
            let (sin, cos) = (-f64::from(own.turned)).to_radians().sin_cos();
            (x, y) = (cos * x - sin * y, sin * x + cos * y);
        }
        x = x / f64::from(own.scale[0]) + 0.5;
        y = y / f64::from(own.scale[1]) + 0.5;
        if own.tile {
            (x, y) = (x - x.floor(), y - y.floor());
        } else if !(0.0..=1.0).contains(&x) || !(0.0..=1.0).contains(&y) {
            return None;
        }
        Some((x.clamp(0.0, 1.0) as f32, y.clamp(0.0, 1.0) as f32))
    }
}

/// The colour asked for so many mm along a line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Sample {
    pub(crate) at: [f64; 2],
    pub(crate) along: f32,
    pub(crate) colour: Option<Rgb>,
}

/// Samples along a line, `spacing` mm apart on every stretch of it and at
/// each of its points. `between` tells how far apart two places are, and
/// `colour` is told the place in mm and the stretch it is on.
///
/// Lengths are those of the line as it is printed. The reference measures
/// them on the part before it is scaled and cuts the printed line by them, so
/// that on a part at twice its size the picture is pressed into the first half
/// of every line.
pub(crate) fn samples(
    points: &[Point2],
    spacing: f32,
    between: impl Fn([f64; 2], [f64; 2]) -> f64,
    mut colour: impl FnMut([f64; 2], usize) -> Option<Rgb>,
) -> Vec<Sample> {
    let mut all = Vec::new();
    let mut before = 0.0f32;
    for (stretch, ends) in points.windows(2).enumerate() {
        let [a, b] = [ends[0], ends[1]].map(|at| [unscaled(at.x), unscaled(at.y)]);
        let long = between(a, b);
        let steps = match long > 1e-9 && spacing > 1e-6 {
            true => (long / f64::from(spacing)).round().max(1.0) as usize,
            false => 0,
        };
        for step in usize::from(stretch > 0)..=steps {
            let share = if steps == 0 {
                0.0
            } else {
                step as f32 / steps as f32
            };
            let at = std::array::from_fn(|axis| a[axis] + (b[axis] - a[axis]) * f64::from(share));
            all.push(Sample {
                at,
                along: before + long as f32 * share,
                colour: colour(at, stretch),
            });
        }
        before += long as f32;
    }
    all
}

/// A stretch of a line in one filament, by the first and the last sample in it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Run {
    pub(crate) from: f32,
    pub(crate) to: f32,
    pub(crate) filament: usize,
}

fn apart(a: Rgb, b: Rgb) -> f32 {
    (0..3)
        .map(|channel| (a[channel] - b[channel]).powi(2))
        .sum()
}

/// The least of what is less than `limit`, the first of equals.
fn least(sizes: impl Iterator<Item = f32>, limit: f32) -> Option<usize> {
    (sizes.enumerate())
        .filter(|(_, size)| *size < limit)
        .fold(None, |best: Option<(usize, f32)>, (at, size)| match best {
            Some((_, least)) if least <= size => best,
            _ => Some((at, size)),
        })
        .map(|(at, _)| at)
}

/// What is laid where a picture leaves a line bare: the filament of each
/// place, and the colours of the loaded ones.
pub(crate) struct Bare<'a> {
    pub(crate) at: &'a dyn Fn([f64; 2]) -> usize,
    pub(crate) colours: &'a [Rgb],
}

/// Gives each sample the filament nearest its colour, what that is off by
/// carried on to the next, and joins what is shorter than `shortest` to the
/// neighbour nearer in colour (`image_fill_dither_segment`). A sample without a
/// colour is laid in what `bare` has there; with none, as the one before it.
pub(crate) fn runs(
    samples: &[Sample],
    filaments: &[(usize, Rgb)],
    shortest: f32,
    bare: Option<&Bare<'_>>,
) -> Vec<Run> {
    let Some(first) = filaments.first() else {
        return Vec::new();
    };
    let mut off = [0.0f32; 3];
    let mut laid = first.0;
    let mut all: Vec<Run> = Vec::new();
    for sample in samples {
        match (sample.colour, bare) {
            (Some(colour), _) => {
                let wanted: Rgb = std::array::from_fn(|channel| colour[channel] + off[channel]);
                let nearest = least(
                    filaments.iter().map(|(_, own)| apart(wanted, *own)),
                    f32::INFINITY,
                );
                let (filament, own) = filaments[nearest.unwrap_or(0)];
                off = std::array::from_fn(|channel| wanted[channel] - own[channel]);
                laid = filament;
            }
            (None, Some(bare)) => {
                off = [0.0; 3];
                laid = (bare.at)(sample.at);
            }
            (None, None) => {}
        }
        match all.last_mut() {
            Some(run) if run.filament == laid => run.to = sample.along,
            _ => all.push(Run {
                from: sample.along,
                to: sample.along,
                filament: laid,
            }),
        }
    }
    let colour_of = |filament: usize| {
        (filaments.iter().find(|(own, _)| *own == filament))
            .map(|(_, colour)| *colour)
            .or_else(|| bare?.colours.get(filament.checked_sub(1)?).copied())
            .unwrap_or(first.1)
    };
    while all.len() > 1 {
        let Some(worst) = least(all.iter().map(|run| run.to - run.from), shortest) else {
            break;
        };
        let into = if worst == 0 {
            1
        } else if worst + 1 == all.len() {
            worst - 1
        } else {
            let to = |other: usize| {
                apart(
                    colour_of(all[worst].filament),
                    colour_of(all[other].filament),
                )
            };
            if to(worst - 1) <= to(worst + 1) {
                worst - 1
            } else {
                worst + 1
            }
        };
        let gone = all[worst];
        let kept = &mut all[into];
        kept.from = kept.from.min(gone.from);
        kept.to = kept.to.max(gone.to);
        all.remove(worst);
    }
    all.dedup_by(|next, before| {
        let same = next.filament == before.filament;
        if same {
            before.to = before.to.max(next.to);
        }
        same
    });
    all
}

/// Where one run ends and the next begins, in mm along the line: halfway
/// between the last sample of one and the first of the other. The reference
/// does so on walls; a top surface's line it cuts by the runs' own lengths,
/// which leave out what lies between them, so that there every change comes
/// earlier than the picture asks for by a sample more than the one before.
pub(crate) fn ends(runs: &[Run]) -> Vec<f64> {
    (runs.windows(2))
        .map(|pair| 0.5 * (f64::from(pair[0].to) + f64::from(pair[1].from)))
        .collect()
}

/// Cuts a line at so many mm along it, into one piece more than there are
/// places. A piece with nothing in it has no points.
pub(crate) fn cut(points: &[Point2], places: &[f64]) -> Vec<Vec<Point2>> {
    let mut pieces = Vec::with_capacity(places.len() + 1);
    let mut piece: Vec<Point2> = points.first().copied().into_iter().collect();
    let mut before = 0.0;
    let mut places = places.iter().copied().peekable();
    for ends in points.windows(2) {
        let (a, b) = (ends[0], ends[1]);
        let long = unscaled(b.x - a.x).hypot(unscaled(b.y - a.y));
        while let Some(at) = places.next_if(|at| *at < before + long) {
            let share = ((at - before) / long).clamp(0.0, 1.0);
            let on = |a: i64, b: i64| a + ((b - a) as f64 * share).round() as i64;
            let here = Point2 {
                x: on(a.x, b.x),
                y: on(a.y, b.y),
            };
            if piece.last() != Some(&here) {
                piece.push(here);
            }
            pieces.push(std::mem::replace(&mut piece, vec![here]));
        }
        if piece.last() != Some(&b) {
            piece.push(b);
        }
        before += long;
    }
    pieces.push(piece);
    pieces.resize(pieces.len() + places.count(), Vec::new());
    for piece in &mut pieces {
        if piece.len() < 2 {
            piece.clear();
        }
    }
    pieces
}

#[cfg(test)]
mod tests;
