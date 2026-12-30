//! The Airbrush of "Color Painting": colour sprayed onto a part as soft
//! as it is laid, kept as a field of its own, and turned into the specks
//! of filament a printer can print (a port of libslic3r/Airbrush/).
//!
//! - [`Field`]: how much of each filament covers the surface, in cells of
//!   0.15 mm keyed by their place and by the way the surface faces, so
//!   that the two faces of a thin wall never share one. It is what is
//!   sprayed on ([`Field::dab`]) and what a project keeps
//!   (`Metadata/airbrush/field_N.bin`, [`Field::to_bytes`]).
//! - [`bake`]: the field to ordinary paint: specks of the grain asked for,
//!   and on walls the steps of mixed filaments the project has. The field
//!   remembers what it painted and what was under it ([`Record`]), so a
//!   later bake replaces its own specks alone, and paint put on with other
//!   tools since stays.
//! - [`Dabs`]: a held button as dabs.
//! - [`Recipe`]: a gradient or a pattern laid at once ([`Field::fill`]).
//!
//! - [`carry()`]: a field onto the mesh its part gets when it is cut,
//!   simplified, joined with another or turned.

mod bake;
mod blob;
mod carry;
mod dabs;
mod fill;
mod noise;
#[cfg(test)]
mod tests;

use std::sync::Arc;

use rustc_hash::FxHashMap;

pub use bake::{Baked, Ladder, Params, Stats, TONE_COVERAGE, bake, clean_grain, touched_up};
pub use carry::{Laid, carry};
pub use dabs::{Dabs, Hit};
pub use fill::{Kind, MAX_STOPS, Near, Passed, Reach, Recipe, Stop, Under, Unfilled};

pub(crate) use crate::selector::{V3, add, cross, dot, length, scale, sub};
use crate::{Mesh, raycast::Tree, selector::code};

/// A cell's side, in millimetres (`AIRBRUSH_CELL_MM`).
pub const CELL: f32 = 0.15;
/// The most filaments sprayed on one part (`AIRBRUSH_MAX_SLOTS`).
pub const MAX_SLOTS: usize = 8;

/// How much of each slot's filament covers a cell, of 255; what is left is
/// the part as it is underneath.
pub type Weights = [u8; MAX_SLOTS];

/// A part's paint: each painted triangle's code, by the triangle's place
/// in the mesh, in order ([`crate::selector::code`]).
pub type Codes = Vec<(u32, String)>;

/// A vector to its length of one; none for one of no length.
pub(crate) fn normal_of(v: V3) -> Option<V3> {
    let l = length(v);
    (l > 0.0).then(|| v.map(|c| c / l))
}

/// The way a triangle faces (`its_face_normal`).
fn face_normal(corners: [V3; 3]) -> V3 {
    let [a, b, c] = corners;
    normal_of(cross(sub(b, a), sub(c, b)))
        .and_then(normal_of)
        .unwrap_or([0.0; 3])
}

/// Which of the six ways a surface faces most: +X, -X, +Y, -Y, +Z, -Z; of
/// equals the first. None for a triangle of no area (`surface_class`).
pub fn facing_of(normal: V3) -> Option<u8> {
    let [x, y, z] = normal.map(|c| f64::from(c).abs());
    if x.max(y).max(z) <= 0.0 || normal.iter().any(|c| c.is_nan()) {
        return None;
    }
    let (axis, value) = if x >= y && x >= z {
        (0, normal[0])
    } else if y >= z {
        (2, normal[1])
    } else {
        (4, normal[2])
    };
    Some(axis + u8::from(value < 0.0))
}

const FIELD: u64 = (1 << 20) - 1;

/// A cell's key: its place, 20 bits an axis, and the way it faces.
pub fn key_at(place: [i64; 3], facing: u8) -> u64 {
    let [i, j, k] = place.map(|v| v as u64 & FIELD);
    (i << 43) | (j << 23) | (k << 3) | u64::from(facing & 7)
}

/// A key's place and the way it faces.
pub fn split_key(key: u64) -> ([i64; 3], u8) {
    let signed = |v: u64| {
        let v = (v & FIELD) as i64;
        if v & (1 << 19) != 0 { v - (1 << 20) } else { v }
    };
    (
        [signed(key >> 43), signed(key >> 23), signed(key >> 3)],
        (key & 7) as u8,
    )
}

/// What the last bake of a field did (`BakeRecord`), its triangles by
/// their places in the mesh it ran on.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Record {
    /// The triangles the airbrush has a say on, in order.
    pub owned: Vec<u32>,
    /// The paint those had before it.
    pub under: Codes,
    /// What it painted on them itself.
    pub baked: Codes,
    /// Whether `baked` is known: files of older versions do not have it.
    pub baked_known: bool,
    /// A number for the whole paint right after ([`paint_hash`]).
    pub paint_hash: u64,
    /// How many triangles the mesh had; 0 for a field never baked.
    pub facets: u32,
}

/// The corners of a box.
type Box3 = [[f64; 3]; 2];

/// Colour sprayed onto a part (`AirbrushField`).
#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    cell: f32,
    /// Where cell (0, 0, 0) begins, in the part's coordinates.
    origin: [f64; 3],
    /// The filaments sprayed, by number from 1.
    slots: Vec<u8>,
    cells: FxHashMap<u64, Weights>,
    /// The box of the mesh it was last on.
    anchor: Option<Box3>,
    /// What it is baked with ([`Params`]), as the reference writes it.
    params: String,
    /// The last gradient or pattern ([`Recipe`]), as the reference writes it.
    recipe: String,
    pub record: Record,
}

impl Default for Field {
    fn default() -> Self {
        Field {
            cell: CELL,
            origin: [0.0; 3],
            slots: Vec::new(),
            cells: FxHashMap::default(),
            anchor: None,
            params: String::new(),
            recipe: String::new(),
            record: Record::default(),
        }
    }
}

/// The box round a mesh.
fn box_of(mesh: &Mesh) -> Option<Box3> {
    let (low, high) = mesh.bounds()?;
    Some([low.map(f64::from), high.map(f64::from)])
}

impl Field {
    pub fn slots(&self) -> &[u8] {
        &self.slots
    }

    /// How many cells hold colour.
    pub fn len(&self) -> usize {
        self.cells.len()
    }

    pub fn is_empty(&self) -> bool {
        self.cells.is_empty()
    }

    /// Whether nothing is left of it: no colour, and no paint it made.
    pub fn is_spent(&self) -> bool {
        self.cells.is_empty() && self.record.owned.is_empty()
    }

    pub fn cell(&self, key: u64) -> Option<&Weights> {
        self.cells.get(&key)
    }

    /// What it was last baked with, when that can be read.
    pub fn params(&self) -> Option<Params> {
        Params::read(&self.params)
    }

    pub fn set_params(&mut self, params: &Params) {
        self.params = params.written();
    }

    /// The slot of a filament, given one where it has none. When all are
    /// taken, one whose filament covers nothing any more is given; none
    /// when there is no such either.
    pub fn slot(&mut self, filament: u8) -> Option<u8> {
        let (slots, at) = self.slots_for(&[filament])?;
        self.slots = slots;
        at[0]
    }

    /// The slots with one for each filament of `wanted`, and which each has:
    /// none for 0, the part as it is. None at all when there is no room.
    fn slots_for(&self, wanted: &[u8]) -> Option<(Vec<u8>, Vec<Option<u8>>)> {
        let mut slots = self.slots.clone();
        let mut covers: Option<[bool; MAX_SLOTS]> = None;
        let mut place = |filament: u8| {
            if let Some(at) = slots.iter().position(|held| *held == filament) {
                return Some(at);
            }
            if slots.len() < MAX_SLOTS {
                slots.push(filament);
                return Some(slots.len() - 1);
            }
            // The reference never frees a slot, though its message says to
            // erase one of the colours first.
            let covers = covers.get_or_insert_with(|| {
                let mut covers = [false; MAX_SLOTS];
                for weights in self.cells.values() {
                    for (covers, weight) in covers.iter_mut().zip(weights) {
                        *covers |= *weight > 0;
                    }
                }
                covers
            });
            let free = (0..MAX_SLOTS).find(|at| !covers[*at] && !wanted.contains(&slots[*at]))?;
            slots[free] = filament;
            Some(free)
        };
        let at = (wanted.iter())
            .map(|&filament| match filament {
                0 => Some(None),
                filament => place(filament).map(|at| Some(at as u8)),
            })
            .collect::<Option<Vec<_>>>()?;
        Some((slots, at))
    }

    fn key_of(&self, p: [f64; 3], facing: u8) -> u64 {
        let side = f64::from(self.cell);
        key_at(
            std::array::from_fn(|axis| ((p[axis] - self.origin[axis]) / side).floor() as i64),
            facing,
        )
    }

    fn set(&mut self, key: u64, weights: Weights) {
        if weights == [0; MAX_SLOTS] {
            self.cells.remove(&key);
        } else {
            self.cells.insert(key, weights);
        }
    }

    /// The colour at a point of a surface facing `facing`: its cell's, or
    /// the mean of the cells beside it when that is empty (`sample`).
    fn sample(&self, p: [f64; 3], facing: u8) -> Option<Weights> {
        if self.cells.is_empty() {
            return None;
        }
        let key = self.key_of(p, facing);
        if let Some(weights) = self.cells.get(&key) {
            return Some(*weights);
        }
        let (at, _) = split_key(key);
        let mut sum = [0_u32; MAX_SLOTS];
        let mut n = 0;
        for axis in 0..3 {
            for step in [1, -1] {
                let mut beside = at;
                beside[axis] += step;
                if let Some(weights) = self.cells.get(&key_at(beside, facing)) {
                    for (sum, weight) in sum.iter_mut().zip(weights) {
                        *sum += u32::from(*weight);
                    }
                    n += 1;
                }
            }
        }
        (n > 0).then(|| sum.map(|sum| ((sum + n / 2) / n) as u8))
    }

    /// Puts it on a mesh: one that is the mesh it was on but for its place
    /// takes the field with it (`attach_to_mesh`).
    pub fn attach(&mut self, mesh: &Mesh) {
        let Some(now) = box_of(mesh) else { return };
        if let Some(was) = self.anchor {
            let size = |b: Box3| -> [f64; 3] { std::array::from_fn(|a| b[1][a] - b[0][a]) };
            let (new, old) = (size(now), size(was));
            let tolerance = 1e-4 * new.iter().fold(1.0_f64, |m, v| m.max(*v));
            let shift: [f64; 3] = std::array::from_fn(|a| now[0][a] - was[0][a]);
            if (0..3).all(|a| (new[a] - old[a]).abs() <= tolerance)
                && shift.iter().any(|s| s.abs() > tolerance)
            {
                for (origin, shift) in self.origin.iter_mut().zip(shift) {
                    *origin += shift;
                }
                // Where its last gradient goes too, which the reference leaves.
                if let Some(mut recipe) = self.recipe() {
                    for point in [&mut recipe.start, &mut recipe.end] {
                        *point = std::array::from_fn(|a| (f64::from(point[a]) + shift[a]) as f32);
                    }
                    self.recipe = recipe.written();
                }
            }
        }
        self.anchor = Some(now);
    }

    /// Its filaments renumbered by `map` (0: the filament is gone, and its
    /// colour with it), with what it remembers of the part's paint, which
    /// has been renumbered from `before` to `after` (`airbrush_remap_field`).
    pub fn renumber(
        &mut self,
        map: &dyn Fn(u8) -> u8,
        before: &[(u32, String)],
        after: &[(u32, String)],
    ) {
        let mut slots: Vec<u8> = Vec::new();
        let to: Vec<Option<usize>> = (self.slots.iter())
            .map(|&slot| {
                let filament = map(slot);
                if filament == 0 {
                    return None;
                }
                Some(
                    slots
                        .iter()
                        .position(|&held| held == filament)
                        .unwrap_or_else(|| {
                            slots.push(filament);
                            slots.len() - 1
                        }),
                )
            })
            .collect();
        let cells = std::mem::take(&mut self.cells);
        for (key, was) in cells {
            let mut now = [0_u8; MAX_SLOTS];
            for (weight, to) in was.iter().zip(&to) {
                if let Some(to) = to {
                    now[*to] = now[*to].saturating_add(*weight);
                }
            }
            self.set(key, now);
        }
        self.slots = slots;
        if let Some(mut params) = self.params() {
            params.base = map(params.base).max(u8::from(params.base > 0));
            self.set_params(&params);
        }
        // The reference leaves its last gradient or pattern the old numbers.
        if let Some(mut recipe) = self.recipe() {
            for stop in recipe.stops.iter_mut().filter(|stop| stop.filament > 0) {
                stop.filament = map(stop.filament);
            }
            self.recipe = recipe.written();
        }
        for codes in [&mut self.record.under, &mut self.record.baked] {
            codes.retain_mut(|(_, text)| match renumbered(text, map) {
                Some(now) => {
                    *text = now;
                    true
                }
                None => false,
            });
        }
        if self.record.facets > 0 && self.record.paint_hash == paint_hash(before) {
            self.record.paint_hash = paint_hash(after);
        }
    }

    // ---- spraying ----

    /// A dab of a stroke; the cells it changed, in order (`dab`).
    pub fn dab(&mut self, surface: &Surface, stroke: &mut Stroke, dab: &Dab) -> Vec<u64> {
        let mut changed = Vec::new();
        if dab.radius <= 0.0 || dab.flow <= 0.0 {
            return changed;
        }
        // The most this dab gives each cell.
        let mut met: FxHashMap<u64, f32> = FxHashMap::default();
        for facet in surface
            .tree
            .within(dab.at.map(f64::from), f64::from(dab.radius))
        {
            if let Some(facing) = surface.facing[facet] {
                self.dab_facet(surface.mesh.triangle(facet), facing, dab, &mut met);
            }
        }
        let mut met: Vec<(u64, f32)> = met.into_iter().collect();
        met.sort_unstable_by_key(|(key, _)| *key);
        for (key, strength) in met {
            let old = self.cells.get(&key).copied().unwrap_or_default();
            let (start, alpha) = stroke.cells.entry(key).or_insert((old, 0.0));
            // What the whole stroke covers over what was there before it, so
            // that rounding never adds up.
            *alpha += strength * (1.0 - *alpha);
            let now = over(start, stroke.slot, *alpha);
            if now != old {
                self.set(key, now);
                changed.push(key);
            }
        }
        changed
    }

    /// One triangle's share of a dab: its cells, sampled at half a cell.
    fn dab_facet(&self, corners: [V3; 3], facing: u8, dab: &Dab, met: &mut FxHashMap<u64, f32>) {
        let mut give = |p: V3| {
            let strength = dab.flow * falloff(length(sub(p, dab.at)), dab.radius, dab.hardness);
            if strength > 0.0 {
                let held = met
                    .entry(self.key_of(p.map(f64::from), facing))
                    .or_insert(0.0);
                *held = held.max(strength);
            }
        };
        let [v0, v1, v2] = corners;
        let n = face_normal(corners);
        // Facing away from the brush: the far side of a wall or a slot.
        if dab.facing != [0.0; 3] && dot(n, dab.facing) <= 0.0 {
            return;
        }
        let away = dot(sub(dab.at, v0), n);
        if away.abs() >= dab.radius {
            return;
        }
        // The disc the dab is in the triangle's plane.
        let centre = sub(dab.at, scale(n, away));
        let r = (dab.radius * dab.radius - away * away).sqrt();
        let Some(flat) = Flat::of(corners, n, 0.5 * self.cell) else {
            return;
        };
        let m = flat.at(centre);
        let (low, high) = flat.bounds();
        let low: [f32; 2] = std::array::from_fn(|k| low[k].max(m[k] - r));
        let high: [f32; 2] = std::array::from_fn(|k| high[k].min(m[k] + r));
        if low[0] > high[0] || low[1] > high[1] {
            return;
        }
        flat.each(low, high, |q, p| {
            let off = [q[0] - m[0], q[1] - m[1]];
            if off[0] * off[0] + off[1] * off[1] <= r * r {
                give(p);
            }
        });
        // One smaller than a step may hold no point of the grid.
        give(add(add(v0, v1), v2).map(|c| c / 3.0));
    }

    // ---- shown before it is baked ----

    /// Cells as squares just over the surface, for the view: each with the
    /// filament that covers most of it and how much is covered, in
    /// quarters, both 0 where nothing is left (`build_overlay_chunk`).
    pub fn squares(&self, cells: impl IntoIterator<Item = u64>) -> Vec<([V3; 4], u8, u8)> {
        let half = 0.5 * self.cell;
        (cells.into_iter())
            .filter_map(|key| {
                let (at, facing) = split_key(key);
                if facing > 5 {
                    return None;
                }
                let weights = self.cells.get(&key).copied().unwrap_or_default();
                let (filament, level) = shown(&weights, &self.slots);
                let side = f64::from(self.cell);
                let mut centre: V3 =
                    std::array::from_fn(|a| (self.origin[a] + (at[a] as f64 + 0.5) * side) as f32);
                let axis = usize::from(facing / 2);
                let out = if facing % 2 == 0 { 1.0 } else { -1.0 };
                centre[axis] += out * (half + 0.15 * self.cell);
                let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
                let corner = |su: f32, sv: f32| {
                    let mut p = centre;
                    p[u] += su * half;
                    p[v] += sv * half;
                    p
                };
                let mut square = [
                    corner(-1.0, -1.0),
                    corner(1.0, -1.0),
                    corner(1.0, 1.0),
                    corner(-1.0, 1.0),
                ];
                if out < 0.0 {
                    square.reverse();
                }
                Some((square, filament, level))
            })
            .collect()
    }
}

/// A triangle laid flat, with a grid of its own on it, so that whatever is
/// laid on it samples the same points.
struct Flat {
    from: V3,
    axes: [V3; 2],
    corners: [[f32; 2]; 3],
    /// Twice its area.
    det: f32,
    step: f32,
}

impl Flat {
    /// None for one of no area.
    fn of(corners: [V3; 3], normal: V3, step: f32) -> Option<Flat> {
        let from = corners[0];
        let along = normal_of(sub(corners[1], from))?;
        let mut flat = Flat {
            from,
            axes: [along, cross(normal, along)],
            corners: [[0.0; 2]; 3],
            det: 0.0,
            step,
        };
        let [a, b, c] = corners.map(|p| flat.at(p));
        flat.corners = [a, b, c];
        flat.det = (b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1]);
        (flat.det != 0.0 && flat.det.is_finite()).then_some(flat)
    }

    fn at(&self, p: V3) -> [f32; 2] {
        self.axes.map(|axis| dot(sub(p, self.from), axis))
    }

    fn bounds(&self) -> ([f32; 2], [f32; 2]) {
        let [a, b, c] = self.corners;
        (
            std::array::from_fn(|k| a[k].min(b[k]).min(c[k])),
            std::array::from_fn(|k| a[k].max(b[k]).max(c[k])),
        )
    }

    /// How much of each corner a point is.
    fn shares(&self, q: [f32; 2]) -> [f32; 3] {
        let ([a, b, c], det) = (self.corners, self.det);
        let l1 = ((b[0] - q[0]) * (c[1] - q[1]) - (c[0] - q[0]) * (b[1] - q[1])) / det;
        let l2 = ((c[0] - q[0]) * (a[1] - q[1]) - (a[0] - q[0]) * (c[1] - q[1])) / det;
        [l1, l2, 1.0 - l1 - l2]
    }

    fn holds(&self, q: [f32; 2]) -> bool {
        let size = self.det.abs().sqrt().max(1e-6);
        (self.shares(q).iter()).all(|l| l * size >= -0.01 * self.step)
    }

    /// The points of the grid on the triangle from `low` to `high`, flat and
    /// in the part.
    fn each(&self, low: [f32; 2], high: [f32; 2], mut visit: impl FnMut([f32; 2], V3)) {
        let from = low.map(|low| (low / self.step).floor() as i32);
        let to = high.map(|high| (high / self.step).ceil() as i32);
        let [x, y] = self.axes;
        for j in from[1]..=to[1] {
            for i in from[0]..=to[0] {
                let q = [i as f32 * self.step, j as f32 * self.step];
                if self.holds(q) {
                    visit(q, add(add(self.from, scale(x, q[0])), scale(y, q[1])));
                }
            }
        }
    }
}

/// The filament that covers most of a cell and how much of it is covered,
/// in quarters rounded up (`overlay_style`).
fn shown(weights: &Weights, slots: &[u8]) -> (u8, u8) {
    let held = &weights[..slots.len().min(MAX_SLOTS)];
    let total: u32 = held.iter().map(|w| u32::from(*w)).sum();
    if total == 0 {
        return (0, 0);
    }
    let mut best = 0;
    for at in 1..held.len() {
        if held[at] > held[best] {
            best = at;
        }
    }
    let covered = total.min(255) as f32 / 255.0;
    let level = ((covered * 4.0 - 1e-4).ceil() as u8).clamp(1, 4);
    (slots[best], level)
}

/// The block of 32 cells a side a cell is in (`overlay_chunk_of`).
pub fn block_of(key: u64) -> u64 {
    let (at, facing) = split_key(key);
    key_at(at.map(|v| v.div_euclid(32)), facing)
}

/// One dab of the brush, in the part's coordinates (`Dab`).
#[derive(Clone, Copy, Debug)]
pub struct Dab {
    pub at: V3,
    pub radius: f32,
    /// Full strength inside this much of the radius, fading to its edge.
    pub hardness: f32,
    /// How much one dab covers at full strength.
    pub flow: f32,
    /// The way back to the viewer: what faces away takes no colour. Zero
    /// for every way.
    pub facing: V3,
}

/// A stroke: what is sprayed, and each cell it met as it was before, with
/// how much of it the stroke has covered.
#[derive(Clone, Debug)]
pub struct Stroke {
    /// None sprays the colour away.
    slot: Option<u8>,
    cells: FxHashMap<u64, (Weights, f32)>,
}

impl Stroke {
    pub fn new(slot: Option<u8>) -> Stroke {
        Stroke {
            slot,
            cells: FxHashMap::default(),
        }
    }
}

/// `alpha` of a slot (or of nothing) over what a cell held
/// (`composite_over`).
fn over(start: &Weights, slot: Option<u8>, alpha: f32) -> Weights {
    let alpha = alpha.clamp(0.0, 1.0);
    let slot = slot.map(usize::from);
    let mut out = [0; MAX_SLOTS];
    let mut others = 0_u32;
    for at in 0..MAX_SLOTS {
        if Some(at) != slot {
            out[at] = (f32::from(start[at]) * (1.0 - alpha)).round() as u8;
            others += u32::from(out[at]);
        }
    }
    if let Some(slot) = slot {
        let now = (f32::from(start[slot]) * (1.0 - alpha) + 255.0 * alpha).round() as u32;
        out[slot] = now.min(255 - others.min(255)) as u8;
    }
    out
}

/// A dab's strength `d` from its middle (`dab_falloff`).
fn falloff(d: f32, radius: f32, hardness: f32) -> f32 {
    if radius <= 0.0 || d >= radius {
        return 0.0;
    }
    let inner = hardness.clamp(0.0, 1.0) * radius;
    if d <= inner {
        return 1.0;
    }
    let t = (radius - d) / (radius - inner);
    t * t * (3.0 - 2.0 * t)
}

/// A mesh ready to be sprayed: the way each triangle faces, and its tree
/// (`AirbrushSurface`).
#[derive(Clone, Debug)]
pub struct Surface {
    mesh: Arc<Mesh>,
    tree: Arc<Tree>,
    facing: Vec<Option<u8>>,
}

impl Surface {
    pub fn new(mesh: Arc<Mesh>, tree: Arc<Tree>) -> Surface {
        let facing = (0..mesh.triangles.len())
            .map(|at| facing_of(face_normal(mesh.triangle(at))))
            .collect();
        Surface { mesh, tree, facing }
    }
}

/// A code with each piece's filament changed by `map`; none when nothing
/// painted is left of it.
fn renumbered(text: &str, map: &dyn Fn(u8) -> u8) -> Option<String> {
    let mut nodes = code::parse(text)?;
    let mut any = false;
    for node in &mut nodes {
        if let code::Node::Leaf(state) = node {
            *state = map(*state);
            any |= *state != 0;
        }
    }
    any.then(|| code::write(&nodes))
}

/// A number for a part's paint, the same as the reference's for the same
/// paint (`paint_hash`): FNV-1a over where each triangle's bits begin and
/// the bits.
pub fn paint_hash(codes: &[(u32, String)]) -> u64 {
    let mut h = 1_469_598_103_934_665_603_u64;
    let mut mix = |v: u64| {
        for byte in v.to_le_bytes() {
            h ^= u64::from(byte);
            h = h.wrapping_mul(1_099_511_628_211);
        }
    };
    mix(codes.len() as u64);
    let mut start = 0_u32;
    for (triangle, text) in codes {
        mix(u64::from(*triangle));
        mix(u64::from(start));
        start += 4 * text.len() as u32;
    }
    mix(u64::from(start));
    let (mut word, mut n) = (0_u64, 0);
    for (_, text) in codes {
        for digit in text.bytes().rev() {
            word |= u64::from(char::from(digit).to_digit(16).unwrap_or(0)) << n;
            n += 4;
            if n == 64 {
                mix(word);
                (word, n) = (0, 0);
            }
        }
    }
    if n > 0 {
        mix(word);
    }
    h
}
