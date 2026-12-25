//! Gradients and patterns laid on a field at once
//! (Airbrush/AirbrushProcedural.cpp): each point of the surface is so far
//! along a ramp of stops, and each stop is a filament or the part as it is.
//! What comes of it is baked as a stroke is.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use rayon::prelude::*;
use rustc_hash::FxHashMap;

use super::{
    Field, Flat, MAX_SLOTS, Mesh, Surface, V3, Weights, add, bake::general, cross, dot,
    face_normal, falloff, length, noise::hash, normal_of, scale, sub,
};

/// The most stops of a ramp (`AIRBRUSH_MAX_STOPS`).
pub const MAX_STOPS: usize = 6;

/// How far along the ramp a point is (`FillKind`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// By its place between where the drag began and where it ended.
    Linear,
    /// By its distance over the surface from where the drag began.
    Radial,
    /// By its height as printed.
    AlongZ,
    /// Smooth noise.
    Noise,
    /// Spots.
    Speckle,
    /// Smooth noise in bands with hard edges, one a stop.
    Camo,
    /// Veins across the height, bent by noise.
    Marble,
}

const KINDS: [(Kind, &str); 7] = [
    (Kind::Linear, "linear"),
    (Kind::Radial, "radial"),
    (Kind::AlongZ, "z"),
    (Kind::Noise, "noise"),
    (Kind::Speckle, "speckle"),
    (Kind::Camo, "camo"),
    (Kind::Marble, "marble"),
];

impl Kind {
    fn name(self) -> &'static str {
        KINDS
            .iter()
            .find(|(kind, _)| *kind == self)
            .map_or("", |(_, name)| name)
    }

    pub fn is_gradient(self) -> bool {
        matches!(self, Kind::Linear | Kind::Radial | Kind::AlongZ)
    }
}

/// A colour on the ramp (`GradientStop`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stop {
    /// 0 for the part as it is.
    pub filament: u8,
    /// Where on the ramp, from 0 to 1.
    pub at: f32,
}

/// Round the drag alone (`AirbrushFillRecipe::Area::Brush`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Near {
    pub radius: f32,
    /// How sharp its edge is, as a dab's.
    pub hardness: f32,
    /// The way back to the viewer: what faces away is left. Zero for every
    /// way.
    pub facing: V3,
}

/// A gradient or a pattern (`AirbrushFillRecipe`), lengths and points in the
/// part's coordinates.
#[derive(Clone, Debug, PartialEq)]
pub struct Recipe {
    pub kind: Kind,
    pub stops: Vec<Stop>,
    /// Where the drag began and ended.
    pub start: V3,
    pub end: V3,
    /// The way up as printed.
    pub up: V3,
    /// How large a pattern's features are.
    pub scale: f32,
    pub contrast: f32,
    pub octaves: u32,
    /// The share of the surface under spots.
    pub amount: f32,
    pub seed: u32,
    /// 1 to replace what is there, less to lay over it.
    pub opacity: f32,
    /// None for the whole part.
    pub near: Option<Near>,
}

impl Default for Recipe {
    fn default() -> Self {
        Recipe {
            kind: Kind::Linear,
            stops: Vec::new(),
            start: [0.0; 3],
            end: [0.0; 3],
            up: [0.0, 0.0, 1.0],
            scale: 8.0,
            contrast: 1.0,
            octaves: 4,
            amount: 0.3,
            seed: 1,
            opacity: 1.0,
            near: None,
        }
    }
}

/// What a fill is laid over.
#[derive(Debug)]
pub enum Under<'a> {
    /// What the field holds.
    Held,
    /// What another one does.
    Other(&'a Field),
    /// What it held before the stroke of the brush this is a part of: a
    /// cell the stroke passes twice gets it once. The reference lays each
    /// stamp over the last, so that a soft rim or a glaze builds up to the
    /// full strength within one stroke.
    Before(&'a mut Passed),
}

/// The cells a stroke has met, each as it was before and how much of the
/// fill it has got.
#[derive(Clone, Debug, Default)]
pub struct Passed(FxHashMap<u64, (Weights, f32)>);

/// Why a recipe cannot be laid (`make_fill_function`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unfilled {
    /// Fewer than two stops.
    Stops,
    /// The part would have more filaments than it can.
    Filaments,
    /// A gradient whose drag went nowhere.
    Direction,
    Radius,
    Height,
}

fn finite(p: V3) -> bool {
    p.iter().all(|c| c.is_finite())
}

impl Recipe {
    /// Its stops in order and every figure within its limits; none with
    /// fewer than two stops (`sanitize`).
    pub fn sound(mut self) -> Option<Recipe> {
        let within = |value: f32, low: f32, high: f32, usual: f32| {
            if value.is_finite() {
                value.clamp(low, high)
            } else {
                usual
            }
        };
        self.stops.retain(|stop| stop.at.is_finite());
        for stop in &mut self.stops {
            stop.at = stop.at.clamp(0.0, 1.0);
        }
        self.stops.sort_by(|a, b| a.at.total_cmp(&b.at));
        self.stops.truncate(MAX_STOPS);
        self.scale = within(self.scale, 0.2, 500.0, 8.0);
        self.contrast = within(self.contrast, 0.0, 8.0, 1.0);
        self.amount = within(self.amount, 0.0, 1.0, 0.3);
        self.opacity = within(self.opacity, 0.0, 1.0, 1.0);
        self.octaves = self.octaves.clamp(1, 8);
        for point in [&mut self.start, &mut self.end] {
            if !finite(*point) {
                *point = [0.0; 3];
            }
        }
        if !finite(self.up) || self.up == [0.0; 3] {
            self.up = [0.0, 0.0, 1.0];
        }
        if let Some(near) = &mut self.near {
            near.radius = within(near.radius, 0.01, 1000.0, 4.0);
            near.hardness = within(near.hardness, 0.0, 1.0, 0.5);
            if !finite(near.facing) {
                near.facing = [0.0; 3];
            }
        }
        (self.stops.len() >= 2).then_some(self)
    }

    /// As the reference writes it, on a field and among the preferences
    /// (`to_string`).
    pub fn written(&self) -> String {
        let point = |p: V3| p.map(general).join(",");
        let stops: Vec<String> = (self.stops.iter())
            .map(|stop| format!("{}@{}", stop.filament, general(stop.at)))
            .collect();
        let mut out = format!(
            "kind={};stops={};start={};end={};up={};scale={};contrast={};octaves={};amount={};seed={};opacity={}",
            self.kind.name(),
            stops.join(","),
            point(self.start),
            point(self.end),
            point(self.up),
            general(self.scale),
            general(self.contrast),
            self.octaves,
            general(self.amount),
            self.seed,
            general(self.opacity)
        );
        if let Some(near) = &self.near {
            out += &format!(
                ";area=brush;radius={};hardness={};facing={}",
                general(near.radius),
                general(near.hardness),
                point(near.facing)
            );
        }
        out
    }

    /// Read back; none for no kind, a figure that is none, or too few stops
    /// (`from_string`).
    pub fn read(text: &str) -> Option<Recipe> {
        let mut recipe = Recipe::default();
        let mut kind = None;
        let mut near = Near {
            radius: 4.0,
            hardness: 0.5,
            facing: [0.0; 3],
        };
        let mut by_brush = false;
        let point = |value: &str| -> Option<V3> {
            let axes: Vec<f32> = (value.split(','))
                .map(|axis| axis.trim().parse().ok())
                .collect::<Option<_>>()?;
            axes.try_into().ok()
        };
        for item in text.split(';') {
            let Some((key, value)) = item.split_once('=') else {
                continue;
            };
            let value = value.trim();
            let number = || value.parse::<f32>().ok();
            match key {
                "kind" => {
                    let found = KINDS.iter().find(|(_, name)| *name == value)?;
                    kind = Some(found.0);
                }
                "stops" => {
                    for stop in value.split(',').filter(|stop| !stop.is_empty()) {
                        let (filament, at) = stop.split_once('@')?;
                        let filament: i64 = filament.trim().parse().ok()?;
                        let at = at.trim().parse().ok()?;
                        // One no filament can have is left out.
                        if let Ok(filament) = u8::try_from(filament) {
                            recipe.stops.push(Stop { filament, at });
                        }
                    }
                }
                "start" => recipe.start = point(value)?,
                "end" => recipe.end = point(value)?,
                "up" => recipe.up = point(value)?,
                "scale" => recipe.scale = number()?,
                "contrast" => recipe.contrast = number()?,
                "octaves" => recipe.octaves = value.parse::<i64>().ok()?.clamp(1, 8) as u32,
                "amount" => recipe.amount = number()?,
                "seed" => recipe.seed = value.parse::<u64>().ok()? as u32,
                "opacity" => recipe.opacity = number()?,
                "area" => by_brush = value == "brush",
                "radius" => near.radius = number()?,
                "hardness" => near.hardness = number()?,
                "facing" => near.facing = point(value)?,
                _ => {}
            }
        }
        recipe.kind = kind?;
        recipe.near = by_brush.then_some(near);
        recipe.sound()
    }

    /// How much of it a point gets (`fill_area_weight`): all with the whole
    /// part, else as a dab along the drag, or for a radial one inside
    /// `radius` with a soft rim outside.
    fn weight(&self, p: V3, radius: f32) -> f32 {
        let Some(near) = &self.near else {
            return 1.0;
        };
        if self.kind == Kind::Radial {
            let d = length(sub(p, self.start));
            if d <= radius {
                return 1.0;
            }
            let rim = radius * 0.5 * (1.0 - near.hardness);
            if rim <= 0.0 || d >= radius + rim {
                return 0.0;
            }
            return fade((radius + rim - d) / rim);
        }
        let along = sub(self.end, self.start);
        let squared = dot(along, along);
        let t = if squared > 0.0 {
            (dot(sub(p, self.start), along) / squared).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let closest = add(self.start, scale(along, t));
        falloff(length(sub(p, closest)), near.radius, near.hardness)
    }

    /// The triangles that may be inside the brush's area, in order; none for
    /// every one.
    fn met(&self, surface: &Surface, radius: f32) -> Option<Vec<usize>> {
        let near = self.near.as_ref()?;
        let (reach, end) = if self.kind == Kind::Radial {
            (1.5 * radius, self.start)
        } else {
            (near.radius, self.end)
        };
        let way = sub(end, self.start);
        let steps = (length(way) / (0.5 * reach).max(1e-3)).ceil().max(1.0) as usize;
        let mut met: Vec<usize> = (0..=steps)
            .flat_map(|step| {
                let at = add(self.start, scale(way, step as f32 / steps as f32));
                surface.tree.within(at.map(f64::from), f64::from(reach))
            })
            .collect();
        met.sort_unstable();
        met.dedup();
        Some(met)
    }
}

// ---- noise ----

fn fade(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

/// A value of 0 to 1 at a corner of the lattice.
fn lattice([x, y, z]: [i32; 3], seed: u32) -> f32 {
    let h = hash(x as u32, y as u32, hash(z as u32, seed, 0x9E37_79B9));
    (h & 0xFF_FFFF) as f32 / 16_777_216.0
}

/// Values of the lattice, smoothly from one to the next (`value_noise`).
fn value_noise(p: V3, seed: u32) -> f32 {
    let floor = p.map(f32::floor);
    let cell = floor.map(|c| c as i32);
    let [u, v, w] = std::array::from_fn(|axis| fade(p[axis] - floor[axis]));
    let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let at = |i: i32, j: i32, k: i32| {
        let corner = [
            cell[0].wrapping_add(i),
            cell[1].wrapping_add(j),
            cell[2].wrapping_add(k),
        ];
        lattice(corner, seed)
    };
    let row = |j: i32, k: i32| lerp(at(0, j, k), at(1, j, k), u);
    lerp(
        lerp(row(0, 0), row(1, 0), v),
        lerp(row(0, 1), row(1, 1), v),
        w,
    )
}

/// `octaves` of it, each twice as fine and half as strong (`fbm_noise`).
fn layered_noise(p: V3, octaves: u32, seed: u32) -> f32 {
    let (mut sum, mut strength, mut whole) = (0.0, 1.0, 0.0);
    let mut q = p;
    for octave in 0..octaves.clamp(1, 8) {
        sum += strength * value_noise(q, hash(seed, octave, 0xF00D));
        whole += strength;
        strength *= 0.5;
        // Moved, so that the lattices don't lie over each other.
        q = add(scale(q, 2.0), [17.13, 31.71, 7.37]);
    }
    sum / whole
}

/// How far the nearest spot's middle is, one to a cell (`worley_f1`).
fn nearest_spot(p: V3, seed: u32) -> f32 {
    let cell = p.map(|c| c.floor() as i32);
    let mut best = f32::MAX;
    for dz in -1..=1 {
        for dy in -1..=1 {
            for dx in -1..=1 {
                let at: [i32; 3] = [
                    cell[0].wrapping_add(dx),
                    cell[1].wrapping_add(dy),
                    cell[2].wrapping_add(dz),
                ];
                let middle: V3 = [
                    at[0] as f32 + lattice(at, seed),
                    at[1] as f32 + lattice(at, seed ^ 0x51ED),
                    at[2] as f32 + lattice(at, seed ^ 0xA5A5),
                ];
                let off = sub(middle, p);
                best = best.min(dot(off, off));
            }
        }
    }
    best.sqrt()
}

/// How far along the ramp a pattern is at a point (`pattern_value`).
fn pattern(recipe: &Recipe, p: V3) -> f32 {
    let size = recipe.scale.max(1e-3);
    let p = p.map(|c| c / size);
    match recipe.kind {
        Kind::Noise => {
            let n = layered_noise(p, recipe.octaves, recipe.seed);
            (0.5 + recipe.contrast * 2.0 * (n - 0.5)).clamp(0.0, 1.0)
        }
        Kind::Speckle => {
            // A ball round each spot; a surface cuts them in discs that cover
            // about 4/3 π r³ of it.
            let radius = (3.0 * recipe.amount.max(0.0) / (4.0 * std::f32::consts::PI))
                .cbrt()
                .clamp(0.0, 0.62);
            if radius <= 0.0 {
                return 0.0;
            }
            let d = nearest_spot(p, recipe.seed);
            let soft = 0.15 * radius / recipe.contrast.max(0.1);
            if d <= radius - soft {
                1.0
            } else if d >= radius {
                0.0
            } else {
                fade((radius - d) / soft)
            }
        }
        Kind::Camo => {
            // Stretched, so that the bands share the surface about evenly.
            let n = layered_noise(p, recipe.octaves.min(3), recipe.seed);
            (0.5 + 2.2 * recipe.contrast.max(0.1) * (n - 0.5)).clamp(0.0, 1.0)
        }
        Kind::Marble => {
            let up = normal_of(recipe.up).unwrap_or(recipe.up);
            let n = layered_noise(p, recipe.octaves, recipe.seed);
            let turn = 2.0 * std::f32::consts::PI;
            0.5 + 0.5 * (turn * dot(p, up) + recipe.contrast * turn * n).sin()
        }
        Kind::Linear | Kind::Radial | Kind::AlongZ => 0.0,
    }
}

/// How much of each stop there is at `t` (`ramp_weights`): the two beside it
/// share, or, `hard`, one band each.
fn shares(stops: &[Stop], t: f32, hard: bool) -> [f32; MAX_STOPS] {
    let mut out = [0.0; MAX_STOPS];
    let t = if t.is_finite() { t } else { 0.0 };
    let Some(last) = stops.len().checked_sub(1) else {
        return out;
    };
    if hard {
        out[((t.max(0.0) * stops.len() as f32) as usize).min(last)] = 1.0;
    } else if t <= stops[0].at {
        out[0] = 1.0;
    } else if t >= stops[last].at {
        out[last] = 1.0;
    } else if let Some(at) = (0..last).find(|at| t <= stops[at + 1].at) {
        let span = stops[at + 1].at - stops[at].at;
        let u = if span > 0.0 {
            (t - stops[at].at) / span
        } else {
            1.0
        };
        out[at] = 1.0 - u;
        out[at + 1] = u;
    }
    out
}

// ---- distances over the surface ----

/// How far each corner of a mesh is from a point on it, over the surface
/// (`geodesic_distances`): along the edges, and straight on the flat patch
/// round the point.
#[derive(Clone, Debug)]
pub struct Reach {
    from: V3,
    far: Vec<f32>,
    flat: Vec<bool>,
}

impl Reach {
    fn new(surface: &Surface, from: V3) -> Reach {
        let mesh = &surface.mesh;
        let mut flat = vec![false; mesh.triangles.len()];
        let straight = |p: &V3| length(sub(*p, from));
        let Some(first) = surface.tree.closest(from.map(f64::from)) else {
            return Reach {
                from,
                far: mesh.vertices.iter().map(straight).collect(),
                flat,
            };
        };
        // Corners at one place are one: a mesh often has them twice along a
        // seam, and the way over the surface goes on across it.
        let size = mesh.bounds().map_or(0.0, |(low, high)| {
            let side = |axis: usize| f64::from(high[axis]) - f64::from(low[axis]);
            (0..3).map(|axis| side(axis).powi(2)).sum::<f64>().sqrt()
        });
        let grid = (1e-6 * size).max(1e-5);
        let mut places: FxHashMap<[i64; 3], u32> = FxHashMap::default();
        let one: Vec<u32> = (mesh.vertices.iter().zip(0..))
            .map(|(p, at)| {
                let place = p.map(|c| (f64::from(c) / grid).round() as i64);
                *places.entry(place).or_insert(at)
            })
            .collect();
        let corners: Vec<[usize; 3]> = (mesh.triangles.iter())
            .map(|triangle| triangle.map(|at| one[at as usize] as usize))
            .collect();
        // The triangles round each corner.
        let mut begin = vec![0_usize; mesh.vertices.len() + 1];
        for corner in corners.iter().flatten() {
            begin[corner + 1] += 1;
        }
        for at in 1..begin.len() {
            begin[at] += begin[at - 1];
        }
        let mut next = begin.clone();
        let mut round = vec![0_usize; 3 * corners.len()];
        for (at, triangle) in corners.iter().enumerate() {
            for corner in triangle {
                round[next[*corner]] = at;
                next[*corner] += 1;
            }
        }
        let round = |corner: usize| &round[begin[corner]..begin[corner + 1]];

        // The flat patch, across edges.
        let normal = |at: usize| face_normal(mesh.triangle(at));
        let level = normal(first);
        let base = mesh.triangle(first)[0];
        let mut stack = vec![first];
        flat[first] = true;
        while let Some(at) = stack.pop() {
            for edge in 0..3 {
                let (a, b) = (corners[at][edge], corners[at][(edge + 1) % 3]);
                for &beside in round(a) {
                    if !flat[beside]
                        && corners[beside].contains(&b)
                        && dot(normal(beside), level) >= 0.99999
                        && (mesh.triangle(beside).iter())
                            .all(|p| dot(sub(*p, base), level).abs() < 1e-4)
                    {
                        flat[beside] = true;
                        stack.push(beside);
                    }
                }
            }
        }

        // From there along the edges, the nearest first (Dijkstra). Lengths
        // are not negative, so their bits are in their order.
        let mut far = vec![f32::INFINITY; mesh.vertices.len()];
        let mut waiting: BinaryHeap<Reverse<(u32, usize)>> = BinaryHeap::new();
        for at in (0..corners.len()).filter(|at| flat[*at]) {
            for &corner in &corners[at] {
                let d = straight(&mesh.vertices[corner]);
                if d < far[corner] {
                    far[corner] = d;
                    waiting.push(Reverse((d.to_bits(), corner)));
                }
            }
        }
        while let Some(Reverse((bits, corner))) = waiting.pop() {
            let d = f32::from_bits(bits);
            if d > far[corner] {
                continue;
            }
            for &triangle in round(corner) {
                for &other in &corners[triangle] {
                    let further = d + length(sub(mesh.vertices[other], mesh.vertices[corner]));
                    if other != corner && further < far[other] {
                        far[other] = further;
                        waiting.push(Reverse((further.to_bits(), other)));
                    }
                }
            }
        }
        let far = (one.iter().zip(&mesh.vertices))
            .map(|(corner, p)| {
                let d = far[*corner as usize];
                // A shell of its own is as far as it is through the air.
                if d.is_finite() { d } else { straight(p) }
            })
            .collect();
        Reach { from, far, flat }
    }

    /// How far a point on a triangle is (`geodesic_at`).
    fn at(&self, mesh: &Mesh, facet: usize, p: V3) -> f32 {
        if self.flat[facet] {
            return length(sub(p, self.from));
        }
        (mesh.triangles[facet].iter())
            .map(|&corner| {
                let corner = corner as usize;
                self.far[corner] + length(sub(p, mesh.vertices[corner]))
            })
            .fold(f32::INFINITY, f32::min)
    }
}

/// How far along the ramp a point of the surface is.
enum Along<'a> {
    Line { from: V3, way: V3, squared: f32 },
    Height { up: V3, low: f32, high: f32 },
    Over { reach: &'a Reach, radius: f32 },
    Pattern(&'a Recipe),
}

impl Along<'_> {
    fn at(&self, mesh: &Mesh, facet: usize, p: V3) -> f32 {
        match self {
            Along::Line { from, way, squared } => dot(sub(p, *from), *way) / squared,
            Along::Height { up, low, high } => (dot(p, *up) - low) / (high - low),
            Along::Over { reach, radius } => reach.at(mesh, facet, p) / radius,
            Along::Pattern(recipe) => pattern(recipe, p),
        }
    }
}

impl Surface {
    /// In square millimetres.
    pub fn area(&self) -> f32 {
        let area = |at: usize| {
            let [a, b, c] = self.mesh.triangle(at);
            0.5 * length(cross(sub(b, a), sub(c, a)))
        };
        (0..self.mesh.triangles.len()).map(area).sum()
    }
}

impl Field {
    /// The cells it holds, in no order.
    pub fn keys(&self) -> impl Iterator<Item = u64> + '_ {
        self.cells.keys().copied()
    }

    /// The last gradient or pattern laid on it.
    pub fn recipe(&self) -> Option<Recipe> {
        Recipe::read(&self.recipe)
    }

    /// An empty one with its filaments and in its place, of cells `side`
    /// across: to show a fill on before it is made (`empty_like`).
    pub fn like(&self, side: f32) -> Field {
        Field {
            cell: side.max(self.cell),
            origin: self.origin,
            slots: self.slots.clone(),
            anchor: self.anchor,
            ..Field::default()
        }
    }

    /// Lays a gradient or a pattern (`apply_fill`); the cells it changed, in
    /// order. Nothing is changed where it cannot be laid. `reach` keeps the
    /// distances from where a radial one begins for the next time.
    pub fn fill(
        &mut self,
        surface: &Surface,
        recipe: &Recipe,
        mut under: Under,
        reach: &mut Option<Reach>,
    ) -> Result<Vec<u64>, Unfilled> {
        let recipe = recipe.clone().sound().ok_or(Unfilled::Stops)?;
        let mesh = &surface.mesh;
        let wanted: Vec<u8> = recipe.stops.iter().map(|stop| stop.filament).collect();
        let holds = match &under {
            Under::Other(other) => other,
            _ => &*self,
        };
        let (slots, slot_of) = holds.slots_for(&wanted).ok_or(Unfilled::Filaments)?;

        let mut radius = 0.0;
        let along = match recipe.kind {
            Kind::Linear => {
                let way = sub(recipe.end, recipe.start);
                let squared = dot(way, way);
                if squared <= 1e-6 {
                    return Err(Unfilled::Direction);
                }
                Along::Line {
                    from: recipe.start,
                    way,
                    squared,
                }
            }
            Kind::AlongZ => {
                let up = recipe.up;
                let (mut low, mut high) = (dot(recipe.start, up), dot(recipe.end, up));
                if (high - low).abs() <= 1e-3 {
                    // A click: the whole height.
                    let heights = mesh.vertices.iter().map(|p| dot(*p, up));
                    (low, high) = heights.fold((f32::MAX, -f32::MAX), |(low, high), h| {
                        (low.min(h), high.max(h))
                    });
                    if high <= low {
                        return Err(Unfilled::Height);
                    }
                }
                Along::Height { up, low, high }
            }
            Kind::Radial => {
                let straight = length(sub(recipe.end, recipe.start));
                if straight <= 1e-3 {
                    return Err(Unfilled::Radius);
                }
                if reach.as_ref().is_none_or(|held| held.from != recipe.start) {
                    *reach = Some(Reach::new(surface, recipe.start));
                }
                let reach = reach.as_ref().ok_or(Unfilled::Radius)?;
                // The end of the drag as far as it is over the surface: on a
                // round part farther than straight through.
                radius = (surface.tree.closest(recipe.end.map(f64::from)))
                    .map(|facet| reach.at(mesh, facet, recipe.end))
                    .filter(|far| far.is_finite())
                    .map_or(straight, |far| far.max(straight));
                Along::Over { reach, radius }
            }
            _ => Along::Pattern(&recipe),
        };

        let only = recipe.met(surface, radius);
        let probes = self.probes(surface, only.as_deref());
        let facing = (recipe.near.as_ref())
            .filter(|_| recipe.kind != Kind::Radial)
            .and_then(|near| normal_of(near.facing));
        // Each cell as it was, how much of the fill it gets, and as it is
        // then.
        let to: Vec<(Weights, f32, Weights)> = probes
            .par_iter()
            .map(|(key, p, facet)| {
                let mut had = 0.0;
                let old = match &under {
                    Under::Held => self.cells.get(key).copied(),
                    Under::Other(other) if other.cell == self.cell => other.cells.get(key).copied(),
                    Under::Other(other) => other.sample(p.map(f64::from), (key & 7) as u8),
                    Under::Before(passed) => match passed.0.get(key) {
                        Some((before, most)) => {
                            had = *most;
                            Some(*before)
                        }
                        None => self.cells.get(key).copied(),
                    },
                }
                .unwrap_or_default();
                let away = facing
                    .is_some_and(|facing| dot(face_normal(mesh.triangle(*facet)), facing) <= 0.0);
                let weight = if away { 0.0 } else { recipe.weight(*p, radius) };
                let weight = weight.clamp(0.0, 1.0).max(had);
                let opacity = recipe.opacity * weight;
                if opacity <= 0.0 {
                    return (old, 0.0, old);
                }
                let t = along.at(mesh, *facet, *p);
                let shares = shares(&recipe.stops, t, recipe.kind == Kind::Camo);
                let mut covered = [0.0_f32; MAX_SLOTS];
                for (slot, share) in slot_of.iter().zip(shares) {
                    if let Some(slot) = slot {
                        covered[usize::from(*slot)] += share;
                    }
                }
                (old, weight, blend(&old, &covered, opacity))
            })
            .collect();

        self.slots = slots;
        let mut changed = Vec::new();
        for ((key, ..), (old, weight, weights)) in probes.into_iter().zip(to) {
            if let Under::Before(passed) = &mut under
                && weight > 0.0
            {
                passed.0.insert(key, (old, weight));
            }
            if self.cells.get(&key).copied().unwrap_or_default() != weights {
                self.set(key, weights);
                changed.push(key);
            }
        }
        self.recipe = recipe.written();
        Ok(changed)
    }

    /// Every cell the surface touches, in order, each with the first point
    /// sampled in it and the triangle that is on (`AirbrushField::fill`): on
    /// the grid a dab samples, so that a fill reaches what a brush would.
    fn probes(&self, surface: &Surface, only: Option<&[usize]>) -> Vec<(u64, V3, usize)> {
        let mut met: FxHashMap<u64, (V3, usize)> = FxHashMap::default();
        let mut visit = |facet: usize| {
            let Some(facing) = surface.facing[facet] else {
                return;
            };
            let corners = surface.mesh.triangle(facet);
            let mut meet = |p: V3| {
                let key = self.key_of(p.map(f64::from), facing);
                met.entry(key).or_insert((p, facet));
            };
            if let Some(flat) = Flat::of(corners, face_normal(corners), 0.5 * self.cell) {
                let (low, high) = flat.bounds();
                flat.each(low, high, |_, p| meet(p));
            }
            let [a, b, c] = corners;
            meet(add(add(a, b), c).map(|c| c / 3.0));
        };
        match only {
            Some(only) => only.iter().for_each(|facet| visit(*facet)),
            None => (0..surface.mesh.triangles.len()).for_each(visit),
        }
        let mut probes: Vec<_> = (met.into_iter())
            .map(|(key, (p, facet))| (key, p, facet))
            .collect();
        probes.sort_unstable_by_key(|(key, ..)| *key);
        probes
    }
}

/// `opacity` of what is asked for over what a cell held.
fn blend(old: &Weights, covered: &[f32; MAX_SLOTS], opacity: f32) -> Weights {
    let mut out: Weights = std::array::from_fn(|slot| {
        let was = f32::from(old[slot]);
        let to = 255.0 * covered[slot].clamp(0.0, 1.0);
        (was + opacity * (to - was)).round().clamp(0.0, 255.0) as u8
    });
    // Rounded, they may come to a step more than there is: off the largest,
    // of equals the first.
    let mut sum: u32 = out.iter().map(|w| u32::from(*w)).sum();
    while sum > 255 {
        let mut largest = 0;
        for slot in 1..MAX_SLOTS {
            if out[slot] > out[largest] {
                largest = slot;
            }
        }
        out[largest] -= 1;
        sum -= 1;
    }
    out
}

#[cfg(test)]
mod tests;
