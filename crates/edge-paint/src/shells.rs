//! Colours from a part's top and bottom faces: what each face is painted,
//! on the layer it closes, and how far that colour is carried into the
//! shell behind it.

use std::collections::{BTreeMap, BTreeSet};

use edge_clip::{ClipError, Join};
use edge_geom::{Coord, ExPolygon, Point2, Polygon, UNITS_PER_MM};
use rayon::prelude::*;

use crate::{Facet, Lines, PaintError, PaintSettings};

/// A patch of face smaller than this, in mm², is too small to count
/// (the reference's `remove_small`, a tenth of a millimetre squared).
const SMALL_PATCH: f64 = 0.01;
/// A triangle whose shadow on the bed is smaller than this, in mm², is
/// taken to stand upright: neither a top nor a bottom.
const UPRIGHT: f64 = 1e-9;

/// The part of a triangle between two heights, seen from above.
fn slab(corners: &[[f32; 3]; 3], low: f64, high: f64) -> Option<Polygon> {
    let mut points: Vec<[f64; 3]> = corners.iter().map(|c| c.map(f64::from)).collect();
    // Cut to above `low`, then to below `high`.
    for (level, keep_above) in [(low, true), (high, false)] {
        if !level.is_finite() {
            continue;
        }
        let inside = |p: &[f64; 3]| {
            if keep_above {
                p[2] >= level
            } else {
                p[2] <= level
            }
        };
        let mut cut = Vec::with_capacity(points.len() + 2);
        for (at, from) in points.iter().enumerate() {
            let to = &points[(at + 1) % points.len()];
            if inside(from) {
                cut.push(*from);
            }
            if inside(from) != inside(to) {
                let t = (level - from[2]) / (to[2] - from[2]);
                cut.push(std::array::from_fn(|axis| {
                    from[axis] + t * (to[axis] - from[axis])
                }));
            }
        }
        points = cut;
        if points.len() < 3 {
            return None;
        }
    }
    let mut polygon = Polygon {
        points: points
            .iter()
            .map(|p| Point2 {
                x: (p[0] * UNITS_PER_MM).round() as Coord,
                y: (p[1] * UNITS_PER_MM).round() as Coord,
            })
            .collect(),
    };
    polygon.points.dedup();
    let area = polygon.signed_area_mm2();
    if polygon.points.len() < 3 || area.abs() < UPRIGHT {
        return None;
    }
    if area < 0.0 {
        polygon.points.reverse();
    }
    Some(polygon)
}

/// How far under the bed a face has to reach for its part to be sunk, in mm
/// (Model.hpp `SINKING_Z_THRESHOLD`).
const SINKING: f64 = -0.001;

/// What one colour is painted all round of the cut at `plane`: the closed
/// loops its faces make there, united (`slice_mesh` over the painted faces
/// alone).
fn all_round(facets: &[Facet], colour: usize, plane: f64) -> Result<Vec<ExPolygon>, ClipError> {
    // Each face's cut runs the same way round the part, so a loop is
    // followed from end to start; two faces meet in the same edge, cut from
    // its lower end by both.
    let mut next: BTreeMap<(Coord, Coord), Vec<Point2>> = BTreeMap::new();
    for facet in facets.iter().filter(|f| f.filament as usize == colour) {
        let (mut into, mut out) = (None, None);
        for (at, from) in facet.corners.iter().enumerate() {
            let to = &facet.corners[(at + 1) % 3];
            let above = |corner: &[f32; 3]| f64::from(corner[2]) >= plane;
            if above(from) == above(to) {
                continue;
            }
            let (low, high) = if above(from) { (to, from) } else { (from, to) };
            let [low, high] = [low, high].map(|corner| corner.map(f64::from));
            let t = (plane - low[2]) / (high[2] - low[2]);
            let [x, y] =
                [0, 1].map(|c| ((low[c] + t * (high[c] - low[c])) * UNITS_PER_MM).round() as Coord);
            let met = Some(Point2 { x, y });
            if above(from) { into = met } else { out = met }
        }
        if let (Some(from), Some(to)) = (into, out)
            && from != to
        {
            next.entry((from.x, from.y)).or_default().push(to);
        }
    }
    let mut loops = Vec::new();
    while let Some((&start, _)) = next.first_key_value() {
        let mut points = Vec::new();
        let mut at = start;
        while let Some(ends) = next.get_mut(&at) {
            let to = ends.pop();
            if ends.is_empty() {
                next.remove(&at);
            }
            let Some(to) = to else { break };
            points.push(to);
            at = (to.x, to.y);
            if at == start {
                break;
            }
        }
        if at == start && points.len() > 2 {
            loops.push(Polygon { points });
        }
    }
    edge_clip::union(&loops)
}

/// The outline of patches that lie beside one another: their sides less
/// those two of them share, which go one way round the one and the other way
/// round the other, joined into loops. Every point is wound round as often
/// as by the patches, so what comes of uniting the loops is the same, and
/// there is far less to unite (`make_slab_loops` joins what is left of the
/// faces' sides so).
fn outline(patches: &[&[Polygon]]) -> Vec<Polygon> {
    let of = |point: &Point2| (point.x, point.y);
    let mut sides: Vec<_> = (patches.iter().copied().flatten())
        .flat_map(|patch| {
            let next = patch.points.iter().cycle().skip(1);
            patch.points.iter().zip(next)
        })
        .map(|(from, to)| {
            let (from, to) = (of(from), of(to));
            (from.min(to), from.max(to), from < to)
        })
        .collect();
    sides.sort_unstable();
    // What is left, by where it begins.
    let mut left = Vec::new();
    for same in sides.chunk_by(|a, b| (a.0, a.1) == (b.0, b.1)) {
        let (low, high, _) = same[0];
        let back = same.iter().take_while(|side| !side.2).count();
        let forth = same.len() - back;
        let side = if forth > back {
            (low, high)
        } else {
            (high, low)
        };
        left.extend(std::iter::repeat_n(side, forth.abs_diff(back)));
    }
    left.sort_unstable();
    // From each side the next not yet taken that begins where it ends. As
    // many end at a point as begin there, so a loop always closes.
    let mut taken = vec![false; left.len()];
    let mut loops = Vec::new();
    for first in 0..left.len() {
        if taken[first] {
            continue;
        }
        let mut points = Vec::new();
        let mut at = first;
        loop {
            taken[at] = true;
            let (from, to) = left[at];
            points.push(Point2 {
                x: from.0,
                y: from.1,
            });
            let begin = left.partition_point(|side| side.0 < to);
            let next = (begin..left.len())
                .take_while(|next| left[*next].0 == to)
                .find(|next| !taken[*next]);
            match next {
                Some(next) if to != left[first].0 => at = next,
                _ => break,
            }
        }
        loops.push(Polygon { points });
    }
    loops
}

/// The parts of a layer's faces an opening leaves anything of, a little
/// widely drawn: stretches along x, in rows one above the other.
struct Room {
    low: Coord,
    row: Coord,
    rows: Vec<Vec<(Coord, Coord)>>,
}

impl Room {
    /// Of the faces of all colours of a layer, `patches`, less what the
    /// layer `beyond` covers. An opening by `small` leaves what a disc that
    /// size fits in, and where none does with the colours taken together
    /// none does in any one of them; their outline is a plain one, whatever
    /// the colours are like. On a steep side, whose faces are strips far
    /// narrower than that, there is no such place, and with it none of the
    /// thousands of shreds an airbrush leaves of the strips.
    fn of(
        patches: &[&[Polygon]],
        beyond: Option<&[ExPolygon]>,
        small: Coord,
    ) -> Result<Self, ClipError> {
        let mut face = edge_clip::union(&outline(patches))?;
        if let Some(beyond) = beyond {
            face = edge_clip::difference(&face, beyond)?;
        }
        // Round, and by a little less: what each colour leaves lies within,
        // however its corners are drawn.
        let round = Join::Round {
            tolerance: small / 50,
        };
        let core = edge_clip::offset(&face, -(small - small / 20), round)?;
        // The outline that is moved to bound what is left is no further from
        // it than a mitred corner reaches, three times as far as a side; nor
        // does what is left out reach it from beyond that.
        let row = small;
        let near = edge_clip::offset(&core, 4 * small + row, Join::Square)?;
        let ends = near.iter().filter_map(ExPolygon::extents);
        let Some((low, high)) = ends.fold(None, |all, (from, to)| {
            let (low, high) = all.unwrap_or((from.y, to.y));
            Some((low.min(from.y), high.max(to.y)))
        }) else {
            return Ok(Self {
                low: 0,
                row,
                rows: Vec::new(),
            });
        };
        let mut rows = vec![Vec::new(); usize::try_from((high - low) / row + 1).unwrap_or(0)];
        let middle = |at: usize| low + at as Coord * row + row / 2;
        for ring in near.iter().flat_map(ExPolygon::rings) {
            let next = ring.points.iter().cycle().skip(1);
            for (from, to) in ring.points.iter().zip(next) {
                let (from, to) = if from.y <= to.y {
                    (from, to)
                } else {
                    (to, from)
                };
                let first = usize::try_from((from.y - low - row / 2).max(0) / row).unwrap_or(0);
                for (at, row) in rows.iter_mut().enumerate().skip(first) {
                    let y = middle(at);
                    if y >= to.y {
                        break;
                    }
                    if y >= from.y {
                        let part = (y - from.y) as f64 / (to.y - from.y) as f64;
                        row.push(from.x + (part * (to.x - from.x) as f64).round() as Coord);
                    }
                }
            }
        }
        let rows = (rows.into_iter())
            .map(|mut met| {
                met.sort_unstable();
                let (pairs, _) = met.as_chunks();
                pairs.iter().map(|&[from, to]| (from, to)).collect()
            })
            .collect();
        Ok(Self { low, row, rows })
    }

    /// Whether any of `patch` may lie there.
    fn holds(&self, patch: &Polygon) -> bool {
        let points = || patch.points.iter();
        let along = || points().map(|point| point.x);
        let up = || points().map(|point| point.y);
        let (Some(left), Some(right)) = (along().min(), along().max()) else {
            return false;
        };
        let (Some(bottom), Some(top)) = (up().min(), up().max()) else {
            return false;
        };
        if top < self.low {
            return false;
        }
        let row = |y: Coord| usize::try_from((y - self.low).max(0) / self.row).unwrap_or(0);
        let rows = self.rows.iter().take(row(top) + 1).skip(row(bottom));
        rows.into_iter().any(|row| {
            let at = row.partition_point(|(_, to)| *to < left);
            row.get(at).is_some_and(|(from, _)| *from <= right)
        })
    }
}

/// What the faces looking up (or, for `up` false, down) show of each
/// colour on each layer: `[colour][layer]`. A face belongs to the layer
/// whose plane is the last below it (the first above it, looking down),
/// and only what the next layer does not cover is a face at all
/// (TriangleMeshSlicer.cpp `slice_mesh_slabs`, and the trimming in
/// `segmentation_top_and_bottom_layers`). What an opening by the colour's
/// own `small` would take away may be left out already.
fn shown(
    outlines: &[&[ExPolygon]],
    planes: &[f64],
    facets: &[Facet],
    colours: usize,
    up: bool,
    bed: Option<f64>,
    small: &[Coord],
) -> Result<Vec<Vec<Vec<ExPolygon>>>, ClipError> {
    let count = planes.len();
    // In single precision, as the corners are and as the reference has them
    // (`zs_from_layers`): a face right at a plane is on both sides of it,
    // not above it by the last digit.
    let planes: Vec<f64> = (planes.iter())
        .map(|plane| f64::from(*plane as f32))
        .collect();
    // The colours with faces under the bed (`is_volume_sinking`).
    let mut sunk = vec![false; colours];
    if let Some(bed) = bed {
        for facet in facets {
            let under = |corner: &[f32; 3]| f64::from(corner[2]) - bed < SINKING;
            sunk[facet.filament as usize] |= facet.corners.iter().any(under);
        }
    }
    // The first layer a face from `low` may be on, going by the planes, which
    // lie one above the other: looking up, the last whose plane is below it,
    // looking down, the first whose plane is not.
    let first_on = |low: f64| {
        if up {
            planes
                .partition_point(|plane| *plane < low)
                .saturating_sub(1)
        } else {
            planes.partition_point(|plane| *plane < low)
        }
    };
    let slabs_of = |facet: &Facet| {
        let mut slabs: Vec<(usize, Polygon)> = Vec::new();
        let [a, b, c] = facet.corners.map(|corner| corner.map(f64::from));
        let facing = (b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1]);
        if (facing > 0.0) != up || facing.abs() / 2.0 < UPRIGHT {
            return slabs;
        }
        let (low, high) = facet
            .corners
            .iter()
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), corner| {
                (low.min(corner[2].into()), high.max(corner[2].into()))
            });
        for layer in first_on(low)..count {
            // Looking up, a layer has what lies from its plane to the
            // next; looking down, from the plane before to its own.
            let (from, to) = if up {
                (
                    planes[layer],
                    planes.get(layer + 1).copied().unwrap_or(f64::INFINITY),
                )
            } else {
                (
                    if layer == 0 {
                        bed.filter(|_| sunk[facet.filament as usize])
                            .unwrap_or(f64::NEG_INFINITY)
                    } else {
                        planes[layer - 1]
                    },
                    planes[layer],
                )
            };
            if high < from {
                break;
            }
            if low > to {
                continue;
            }
            if let Some(patch) = slab(&facet.corners, from, to) {
                slabs.push((layer, patch));
            }
        }
        slabs
    };
    let mut patches: Vec<Vec<Vec<Polygon>>> = vec![vec![Vec::new(); count]; colours];
    for some in facets.chunks(1 << 16) {
        let slabs: Vec<_> = some.par_iter().map(slabs_of).collect();
        for (facet, slabs) in some.iter().zip(slabs) {
            for (layer, patch) in slabs {
                patches[facet.filament as usize][layer].push(patch);
            }
        }
    }
    let mut cut = vec![Vec::new(); colours];
    if let (false, Some(first)) = (up, planes.first()) {
        for (colour, cut) in cut.iter_mut().enumerate().filter(|(at, _)| sunk[*at]) {
            *cut = all_round(facets, colour, *first)?;
        }
    }
    let beyond = |layer: usize| {
        let beyond = if up {
            outlines.get(layer + 1)
        } else {
            layer.checked_sub(1).map(|below| &outlines[below])
        };
        beyond.copied().filter(|beyond| !beyond.is_empty())
    };
    // An island of a face that keeps anything is more than a small patch.
    let least = small.iter().copied().min().unwrap_or(0);
    let opened = least as f64 * least as f64 * 3.0 >= SMALL_PATCH * 1e12;
    let rooms: Vec<Option<Room>> = (0..count)
        .into_par_iter()
        .map(|layer| {
            let all: Vec<&[Polygon]> = patches.iter().map(|own| own[layer].as_slice()).collect();
            let few = all.iter().map(|own| own.len()).sum::<usize>() < 100;
            if !opened || few || (layer == 0 && cut.iter().any(|cut| !cut.is_empty())) {
                return Ok(None);
            }
            Room::of(&all, beyond(layer), least).map(Some)
        })
        .collect::<Result<_, ClipError>>()?;
    patches
        .into_par_iter()
        .zip(cut)
        .map(|(by_layer, cut)| {
            by_layer
                .into_par_iter()
                .enumerate()
                .map(|(layer, mut patches)| {
                    if let Some(room) = &rooms[layer] {
                        patches.retain(|patch| room.holds(patch));
                    }
                    let cut: &[ExPolygon] = if layer == 0 { &cut } else { &[] };
                    if patches.is_empty() && cut.is_empty() {
                        return Ok(Vec::new());
                    }
                    let mut face = edge_clip::union(&outline(&[&patches]))?;
                    if !cut.is_empty() {
                        face.extend_from_slice(cut);
                        face = edge_clip::union_ex(&face)?;
                    }
                    if let Some(beyond) = beyond(layer) {
                        face = edge_clip::difference(&face, beyond)?;
                    }
                    face.retain(|piece| piece.area_mm2() >= SMALL_PATCH);
                    Ok(face)
                })
                .collect()
        })
        .collect()
}

/// `EPSILON` of the reference, in mm.
const EPSILON: f64 = 1e-4;

/// How many layers a shell behind the face on layer `face` takes, the
/// face's own among them: `layers`, or more where they are thinner than
/// `thickness` together, walked over the layers as they lie; none where
/// `layers` is none (`effective_shell_layers_by_thickness`). `z` holds each
/// layer's bottom and top.
pub(crate) fn shell_layers(
    z: &[[f64; 2]],
    face: usize,
    up: bool,
    layers: usize,
    thickness: f64,
) -> usize {
    if layers == 0 || thickness <= 0.0 {
        return layers;
    }
    let mut walked = 0;
    if up {
        let base = z[face][1];
        let mut ran_off = true;
        for other in (0..face).rev() {
            walked += 1;
            if base - z[other][1] >= thickness - EPSILON {
                ran_off = false;
                break;
            }
        }
        if ran_off {
            walked += 1;
        }
    } else {
        let base = z[face][0];
        let mut ran_off = true;
        for other in &z[face + 1..] {
            walked += 1;
            if other[0] - base >= thickness - EPSILON {
                ran_off = false;
                break;
            }
        }
        if ran_off {
            walked += 1;
        }
    }
    layers.max(walked)
}

/// What top and bottom faces claim of each layer, by colour.
pub(crate) struct Faces {
    /// `[layer][colour]`, unpainted (0) among them, no two colours
    /// overlapping.
    pub claims: Vec<Vec<Vec<ExPolygon>>>,
    /// Where the depth is bounded, each painted colour's claims as far as
    /// the shell alone takes them, not trimmed by the other colours'
    /// (`legacy_top_and_bottom_layers`): `[layer][colour]`.
    pub legacy: Option<Vec<Vec<Vec<ExPolygon>>>>,
}

/// One face's claims, as (layer, kind, regions).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// On the face's own layer.
    Own,
    /// On a layer behind it, within the shell.
    Shell,
    /// On a layer behind it, past the shell: only where a bounded depth
    /// carries paint deeper than the shell.
    Deeper,
}

/// What top and bottom faces claim of each layer, by colour, unpainted
/// (0) among them (`segmentation_top_and_bottom_layers`).
///
/// A face claims its own layer where it shows, and the layers of shell
/// behind it: on each, what still lies within the outlines of all the
/// layers from the face to it, drawn in by a wall and a space for every
/// layer gone, and besides that the part of the face no wall stands on,
/// drawn in by the one wall. On a layer a face showing there wins over
/// colour carried in from another layer, and of two colours carried in
/// the lower number wins.
///
/// Where the depth is bounded and at least a wall stack, a painted face
/// is carried as deep as the depth is thick, whole as far as a wall stack
/// from each layer's outline (a shell of even thickness measured square
/// to the surface, whatever its slope), but a flat face no deeper than
/// its shell; and slivers are filtered from what all faces carry to a
/// layer together rather than from each step.
pub(crate) fn faces(
    outlines: &[&[ExPolygon]],
    planes: &[f64],
    z: &[[f64; 2]],
    facets: &[Facet],
    colours: usize,
    settings: &PaintSettings,
) -> Result<Faces, PaintError> {
    let count = planes.len();
    let none = || vec![vec![Vec::new(); colours]; count];
    let depth = &settings.depth;
    let bounded = depth.bounded();
    let claims = |shell: crate::Shell| shell.layers > 0 || shell.penetration > 0;
    if !claims(settings.top) && !claims(settings.bottom) {
        return Ok(Faces {
            claims: none(),
            legacy: bounded.then(none),
        });
    }
    let wall_of = |colour: usize| settings.lines(colour).keeps;
    // Painted colours are carried as deep as the depth where it is at
    // least a wall stack (`LayerColorStat::normal_shell`), give or take
    // `SCALED_EPSILON`.
    let normal = |colour: usize| {
        let wall = wall_of(colour);
        bounded
            && colour > 0
            && wall > 0
            && f64::from(crate::depth::scaled_f32(depth.normal)) + 100.0 >= wall as f64
    };
    let join = Join::MITER;
    // Each layer's outline grown and shrunk by a wall stack, which every
    // face reaching it uses.
    let walls: BTreeSet<Coord> = (0..colours).map(wall_of).collect();
    type Reach = (Vec<Vec<ExPolygon>>, Vec<Vec<ExPolygon>>);
    let by_wall: BTreeMap<Coord, Reach> = walls
        .into_iter()
        .map(|wall| {
            let reach = outlines
                .par_iter()
                .map(|outline| -> Result<_, ClipError> {
                    Ok((
                        edge_clip::offset(outline, wall, join)?,
                        edge_clip::offset(outline, -wall, join)?,
                    ))
                })
                .collect::<Result<Vec<_>, _>>()?
                .into_iter()
                .unzip();
            Ok((wall, reach))
        })
        .collect::<Result<_, ClipError>>()?;
    // On its own layer, and carried into the others from above and from
    // below, as far as the shell takes it (and past it): [layer][colour].
    let (mut own, mut legacy) = (none(), none());
    let mut carried = [none(), none()];
    for up in [true, false] {
        let shell = if up { settings.top } else { settings.bottom };
        if !claims(shell) {
            continue;
        }
        let small: Vec<Coord> = (0..colours)
            .map(|colour| settings.lines(colour).small)
            .collect();
        let shown = shown(outlines, planes, facets, colours, up, settings.bed, &small)?;
        type Claim = (usize, Kind, Vec<ExPolygon>);
        let claims: Vec<Vec<Vec<Claim>>> = shown
            .par_iter()
            .enumerate()
            .map(|(colour, by_layer)| {
                let (lines, wall) = (settings.lines(colour), wall_of(colour));
                let (grown, shrunk) = &by_wall[&wall];
                by_layer
                    .par_iter()
                    .enumerate()
                    .map(|(layer, face)| -> Result<Vec<Claim>, ClipError> {
                        let face = edge_clip::opening(face, lines.small, join)?;
                        let face = if settings.classic && colour > 0 {
                            drop_unprintable(&face, lines, outlines[layer], wall)?
                        } else {
                            face
                        };
                        if face.is_empty() {
                            return Ok(Vec::new());
                        }
                        let shell_layers =
                            shell_layers(z, layer, up, shell.layers, shell.thickness);
                        let deep = normal(colour);
                        let descent = if deep && shell.layers > 0 {
                            shell_layers.max(shell_layers_of(z, layer, up, depth.normal))
                        } else {
                            shell_layers
                        }
                        .max(shell.penetration);
                        // Colour carried through a number of layers of its
                        // own is all shell (`compute_layer_color_stat`).
                        let shell_layers = shell_layers.max(shell.penetration);
                        // The layer next to the face, beyond it, grown by a
                        // wall stack.
                        let beyond = if up {
                            Some(layer + 1).filter(|above| *above < count)
                        } else {
                            layer.checked_sub(1)
                        };
                        let beyond = beyond
                            .filter(|beyond| !outlines[*beyond].is_empty())
                            .map(|beyond| grown[beyond].as_slice());
                        // The part of the face no wall of the next layer
                        // stands on (`exposed_surface_part`), all of it
                        // where the depth carries the face whole.
                        let bare = match beyond {
                            Some(beyond) if !deep => edge_clip::difference(&face, beyond)?,
                            _ => face.clone(),
                        };
                        // Where the depth goes deeper than the shell, the
                        // flat parts of the face stop at the shell.
                        let flat = if deep && descent > shell_layers {
                            flat_cap(&face, beyond, wall)?
                        } else {
                            Vec::new()
                        };
                        let mut claims = vec![(layer, Kind::Own, face.clone())];
                        let mut within = outlines[layer].to_vec();
                        let mut inset = 0;
                        // Down from a top, never as far as the first
                        // layer; up from a bottom, to the last.
                        let behind: Vec<usize> = if up {
                            let stop = layer.saturating_sub(descent);
                            (stop + 1..layer).rev().collect()
                        } else {
                            (layer + 1..(layer + descent).min(count)).collect()
                        };
                        let mut deposited = false;
                        // The face drawn in by a wall stack a layer only
                        // shrinks as it goes: once gone it stays gone.
                        let mut drawn_in = true;
                        for other in behind {
                            inset -= wall;
                            within = edge_clip::intersection(&within, outlines[other])?;
                            let mut reached = if drawn_in {
                                edge_clip::intersection(
                                    &face,
                                    &edge_clip::offset(&within, inset, join)?,
                                )?
                            } else {
                                Vec::new()
                            };
                            drawn_in = !reached.is_empty();
                            if !bare.is_empty() {
                                let reachable = edge_clip::intersection(&bare, &within)?;
                                if deep && reachable.is_empty() {
                                    break;
                                }
                                reached
                                    .extend(edge_clip::intersection(&reachable, &shrunk[other])?);
                                reached = edge_clip::union_ex(&reached)?;
                            }
                            let steps = other.abs_diff(layer);
                            if !flat.is_empty() && steps >= shell_layers {
                                reached = edge_clip::difference(&reached, &flat)?;
                            }
                            if !deep {
                                reached = edge_clip::opening(&reached, lines.small, join)?;
                            }
                            if reached.is_empty() {
                                if deep && !deposited {
                                    continue;
                                }
                                break;
                            }
                            deposited = true;
                            let kind = if steps < shell_layers {
                                Kind::Shell
                            } else {
                                Kind::Deeper
                            };
                            claims.push((other, kind, reached));
                        }
                        Ok(claims)
                    })
                    .collect::<Result<Vec<_>, _>>()
            })
            .collect::<Result<_, _>>()?;
        let side = usize::from(!up);
        for (colour, by_layer) in claims.into_iter().enumerate() {
            for (layer, kind, regions) in by_layer.into_iter().flatten() {
                match kind {
                    Kind::Own => own[layer][colour].extend(regions),
                    Kind::Shell => {
                        if bounded {
                            legacy[layer][colour].extend(regions.iter().cloned());
                        }
                        carried[side][layer][colour].extend(regions);
                    }
                    Kind::Deeper => carried[side][layer][colour].extend(regions),
                }
            }
        }
    }

    let [from_top, from_bottom] = carried;
    let claims = own
        .par_iter()
        .zip(from_top)
        .zip(from_bottom)
        .map(
            |((own, from_top), from_bottom)| -> Result<Vec<Vec<ExPolygon>>, ClipError> {
                let mut claims: Vec<Vec<ExPolygon>> = own
                    .iter()
                    .map(|regions| edge_clip::union_ex(regions))
                    .collect::<Result<_, _>>()?;
                let showing: Vec<ExPolygon> =
                    edge_clip::union_ex(&claims.iter().flatten().cloned().collect::<Vec<_>>())?;
                for (colour, claim) in claims.iter_mut().enumerate() {
                    let (top, bottom) = (&from_top[colour], &from_bottom[colour]);
                    if top.is_empty() && bottom.is_empty() {
                        continue;
                    }
                    let small = settings.lines(colour).small;
                    let behind = if normal(colour) {
                        // Filtered as a band, top and bottom apart.
                        let mut behind =
                            edge_clip::opening(&edge_clip::union_ex(top)?, small, join)?;
                        behind.extend(edge_clip::opening(
                            &edge_clip::union_ex(bottom)?,
                            small,
                            join,
                        )?);
                        behind
                    } else {
                        top.iter().chain(bottom).cloned().collect()
                    };
                    let behind = edge_clip::difference(&edge_clip::union_ex(&behind)?, &showing)?;
                    claim.extend(behind);
                    *claim = edge_clip::union_ex(claim)?;
                }
                // Painted colours in order, each giving way to those before
                // it; what is unpainted gives way to them all.
                let mut taken: Vec<ExPolygon> = Vec::new();
                for claim in claims.iter_mut().skip(1) {
                    if !taken.is_empty() {
                        *claim = edge_clip::difference(claim, &taken)?;
                    }
                    taken.extend(claim.iter().cloned());
                }
                if !taken.is_empty() {
                    claims[0] = edge_clip::difference(&claims[0], &taken)?;
                }
                Ok(claims)
            },
        )
        .collect::<Result<_, _>>()?;
    // How far each painted colour reaches with the shell alone: its own
    // faces and what they carry within the shell, filtered as the claims
    // are where the depth carries paint deeper.
    let legacy = if bounded {
        Some(
            own.into_par_iter()
                .zip(legacy)
                .map(|(own, legacy)| -> Result<Vec<Vec<ExPolygon>>, ClipError> {
                    own.into_iter()
                        .zip(legacy)
                        .enumerate()
                        .map(|(colour, (mut reach, legacy))| {
                            reach.extend(legacy);
                            if reach.is_empty() {
                                return Ok(reach);
                            }
                            let reach = edge_clip::union_ex(&reach)?;
                            if normal(colour) {
                                edge_clip::opening(&reach, settings.lines(colour).small, join)
                            } else {
                                Ok(reach)
                            }
                        })
                        .collect()
                })
                .collect::<Result<_, _>>()?,
        )
    } else {
        None
    };
    Ok(Faces { claims, legacy })
}

/// How many layers a face reaches through to cover `mm`, the face's own
/// among them: [`shell_layers`] with one layer asked for.
fn shell_layers_of(z: &[[f64; 2]], face: usize, up: bool, mm: f32) -> usize {
    shell_layers(z, face, up, 1, f64::from(mm))
}

/// The flat parts of a face: each piece of it more than a wall stack from
/// the next layer's outline (`beyond`, given grown by the wall stack; or
/// all of it, with none) that is still there
/// opened by a wall stack (by three quarters of one, with no next layer),
/// grown back by two and kept within the face (`flat_cap_component_ex`).
fn flat_cap(
    face: &[ExPolygon],
    beyond: Option<&[ExPolygon]>,
    wall: Coord,
) -> Result<Vec<ExPolygon>, ClipError> {
    let join = Join::MITER;
    let (exposed, opening) = match beyond {
        Some(beyond) if wall > 0 => (edge_clip::difference(face, beyond)?, wall),
        _ => (face.to_vec(), (0.75 * wall as f64).round() as Coord),
    };
    if exposed.is_empty() {
        return Ok(Vec::new());
    }
    edge_clip::intersection(
        face,
        &edge_clip::offset(
            &edge_clip::opening(&exposed, opening, join)?,
            2 * wall,
            join,
        )?,
    )
}

/// A painted face's islands with no room for a classic wall's first loop
/// that lie a wall stack or more inside the layer, dropped whole
/// (`drop_unprintable_painted_islands`): classic walls print nothing in
/// them, so they would be taken from the part's own filament and left
/// empty.
fn drop_unprintable(
    face: &[ExPolygon],
    lines: &Lines,
    layer: &[ExPolygon],
    edge_band: Coord,
) -> Result<Vec<ExPolygon>, ClipError> {
    /// `INSET_OVERLAP_TOLERANCE`.
    const OVERLAP: f64 = 0.4;
    let core =
        0.5 * (lines.wall_width as f64 + (1.0 - OVERLAP) * lines.wall_spacing as f64) - 100.0;
    if face.is_empty() || core <= 0.0 || edge_band <= 0 {
        return Ok(face.to_vec());
    }
    let join = Join::MITER;
    let mut points: Vec<Point2> = Vec::new();
    let mut add = |pieces: Vec<ExPolygon>| -> Result<(), ClipError> {
        for piece in pieces {
            let inner = edge_clip::offset(std::slice::from_ref(&piece), -100, join)?;
            let used = inner.first().unwrap_or(&piece);
            if let Some(&point) = used.contour.points.first() {
                points.push(point);
            }
        }
        Ok(())
    };
    add(edge_clip::offset(face, -(core.round() as Coord), join)?)?;
    add(edge_clip::difference(
        face,
        &edge_clip::offset(layer, -edge_band, join)?,
    )?)?;
    if points.is_empty() {
        return Ok(Vec::new());
    }
    Ok(face
        .iter()
        .filter(|piece| {
            points
                .iter()
                .any(|&point| crate::depth::contains(piece, point))
        })
        .cloned()
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slope_shows_on_the_layers_it_runs_through_and_no_other() {
        // One face over 10 x 10 mm, rising from 1.0 to 1.8 mm along x, and
        // a flat one at 0.6 mm beside it.
        let planes: Vec<f64> = (1..=15).map(|layer| 0.2 * f64::from(layer)).collect();
        let outlines = vec![&[][..]; planes.len()];
        let shown = |up: bool| -> Vec<Vec<usize>> {
            let facet = |mut corners: [[f32; 3]; 3], filament| {
                if !up {
                    corners.swap(1, 2);
                }
                Facet { corners, filament }
            };
            let facets = [
                facet([[0.0, 0.0, 1.0], [10.0, 0.0, 1.8], [0.0, 10.0, 1.0]], 0),
                facet([[0.0, 20.0, 0.7], [9.0, 20.0, 0.7], [0.0, 29.0, 0.7]], 1),
            ];
            let found = super::shown(&outlines, &planes, &facets, 2, up, None, &[0, 0]).unwrap();
            (found.iter())
                .map(|layers| {
                    let on = |at: &usize| !layers[*at].is_empty();
                    (0..layers.len()).filter(on).collect()
                })
                .collect()
        };
        // The planes from 1.0 to 1.6 are below it somewhere, and looking down
        // those from 1.2 to 1.8 above it.
        assert_eq!(shown(true), [vec![4, 5, 6, 7], vec![2]]);
        assert_eq!(shown(false), [vec![5, 6, 7, 8], vec![3]]);
    }

    fn ring(points: &[(f64, f64)]) -> Polygon {
        Polygon {
            points: (points.iter())
                .map(|&(x, y)| Point2::from_mm(x, y))
                .collect(),
        }
    }

    #[test]
    fn patches_side_by_side_have_one_outline() {
        // A square of four triangles about its middle.
        let corners = [(0.0, 0.0), (4.0, 0.0), (4.0, 4.0), (0.0, 4.0)];
        let mut patches: Vec<Polygon> = (0..4)
            .map(|at| ring(&[corners[at], corners[(at + 1) % 4], (2.0, 2.0)]))
            .collect();
        let found = outline(&[&patches]);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].points.len(), 4);
        // Split over two colours it is the same.
        let (some, others) = patches.split_at(1);
        assert_eq!(outline(&[some, others]), found);
        // Without one of them the way goes in to the middle and out again,
        // and one that only meets the rest at a corner is a loop of its own
        // or goes on from there: the area is what tells.
        patches.remove(3);
        assert_eq!(outline(&[&patches])[0].points.len(), 5);
        patches.push(ring(&[(4.0, 4.0), (6.0, 4.0), (6.0, 6.0)]));
        let area = |rings: &[Polygon]| {
            let all = edge_clip::union(rings).unwrap();
            all.iter().map(ExPolygon::area_mm2).sum::<f64>()
        };
        assert_eq!(area(&outline(&[&patches])), 14.0);
        // Two that cover the same are not a hole.
        let twice = [ring(&corners), ring(&corners)];
        assert_eq!(area(&outline(&[&twice])), 16.0);
    }

    #[test]
    fn only_what_an_opening_leaves_something_of_is_looked_at() {
        let small = edge_geom::scaled(0.1);
        let strip =
            |y: f64, high: f64| ring(&[(0.0, y), (10.0, y), (10.0, y + high), (0.0, y + high)]);
        // Two strips of 0.15 mm side by side in two colours, which only
        // together are wider than an opening by 0.1 mm takes away; and one
        // far from them that is as narrow by itself.
        let (one, two, lone) = (strip(0.0, 0.15), strip(0.15, 0.15), strip(5.0, 0.15));
        let colours = [vec![one.clone(), lone.clone()], vec![two.clone()]];
        let all: Vec<&[Polygon]> = colours.iter().map(Vec::as_slice).collect();
        let room = Room::of(&all, None, small).unwrap();
        assert!(room.holds(&one) && room.holds(&two));
        assert!(!room.holds(&lone));
        assert!(room.holds(&strip(-5.0, 20.0)));
        assert!(!room.holds(&ring(&[(12.0, 0.0), (13.0, 0.0), (12.0, 0.3)])));
        // Under another layer there is no face.
        let above = edge_clip::union(&[strip(-1.0, 1.2)]).unwrap();
        let room = Room::of(&all, Some(&above), small).unwrap();
        assert!(!room.holds(&one) && !room.holds(&two));
    }

    #[test]
    fn a_side_in_shreds_shows_nothing_and_a_top_all_the_same() {
        // A top of 10 x 10 mm at 0.7 and beside it a side that falls 10.8 mm
        // within 0.5 mm, each in 128 triangles of two colours, one to a half.
        // An opening by 0.1 mm leaves nothing of the 0.01 mm a layer shows of
        // the side.
        let planes: Vec<f64> = (1..=60).map(|layer| 0.2 * f64::from(layer)).collect();
        let outlines = vec![&[][..]; planes.len()];
        let mut facets = Vec::new();
        for y in 0..64_u8 {
            let along = |at: u8| 10.0 / 64.0 * f32::from(y + at);
            let top = |i: u8, j: u8| [10.0 * f32::from(i), along(j), 0.7];
            let side = |i: u8, j: u8| {
                let i = f32::from(i);
                [20.0 + 0.5 * i, along(j), 10.9 - 10.8 * i]
            };
            for corners in [
                [top(0, 0), top(1, 0), top(1, 1)],
                [top(0, 0), top(1, 1), top(0, 1)],
                [side(0, 0), side(1, 0), side(1, 1)],
                [side(0, 0), side(1, 1), side(0, 1)],
            ] {
                let filament = y / 32;
                facets.push(Facet { corners, filament });
            }
        }
        let shown = |small: Coord| {
            super::shown(&outlines, &planes, &facets, 2, true, None, &[small; 2]).unwrap()
        };
        let small = edge_geom::scaled(0.1);
        let (all, room) = (shown(0), shown(small));
        let open = |face: &Vec<ExPolygon>| edge_clip::opening(face, small, Join::MITER).unwrap();
        let mut islands = [0, 0];
        for (all, room) in all.iter().flatten().zip(room.iter().flatten()) {
            assert_eq!(open(all), open(room));
            islands[0] += all.len();
            islands[1] += room.len();
        }
        // The two halves of the top, and of the side on each of the layers
        // it runs through before.
        assert_eq!(islands[1], 2);
        assert!(islands[0] > 2 * 50, "{islands:?}");
    }
}
