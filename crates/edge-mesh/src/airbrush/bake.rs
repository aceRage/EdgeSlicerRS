//! The field turned into paint (Airbrush/AirbrushBake.cpp): each triangle
//! cut to leaves a quarter of the grain across, the leaves gathered in
//! cells of one grain in the plane the surface faces most, the field's mean
//! over each cell held against an even noise, and the whole cell given one
//! filament, a step of a mixed one, or left as it was.

use std::collections::BTreeMap;

use rayon::prelude::*;
use rustc_hash::{FxHashMap, FxHashSet};

use super::{
    Codes, Field, MAX_SLOTS, Record, V3, Weights, add, dot, face_normal, facing_of, length,
    noise::{hash, threshold},
    paint_hash, sub,
};
use crate::{Mesh, selector::code};

/// Above about this much covered, specks read as a tone
/// (`AIRBRUSH_TONE_COVERAGE`).
pub const TONE_COVERAGE: f32 = 0.35;
/// The most leaves one bake looks at; past it they get larger, the grain
/// stays (`AIRBRUSH_MAX_LEAVES`).
const MAX_LEAVES: usize = 8_000_000;
/// The most times a triangle is halved (`AIRBRUSH_MAX_DEPTH`).
const MAX_DEPTH: u32 = 7;
/// The nozzle the figures below are of, and the smallest grain at all
/// (`AIRBRUSH_REFERENCE_NOZZLE_MM`, `AIRBRUSH_MIN_GRAIN_MM`).
const NOZZLE: f32 = 0.4;
const MIN_GRAIN: f32 = 0.1;

/// The mixed filament that prints `step` of `steps` of the second filament
/// over the first, if the project has one (`LadderLookup`).
pub type Ladder<'a> = dyn Fn(u8, u8, u32, u32) -> Option<u8> + Sync + 'a;

/// What a field is baked with (`AirbrushBakeParams`), lengths as printed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Params {
    pub grain: f32,
    pub min_grain: f32,
    /// Not followed any more by the reference either; kept as written.
    pub min_grain_top: f32,
    /// From here on (of the upright part of the way a triangle faces) it is
    /// a top or a bottom, which gets no mix steps.
    pub flat_cos: f32,
    /// The steps of a mix; below 2 for none.
    pub steps: u32,
    /// How far round a cell the tone is taken for a mix step.
    pub low_pass: f32,
    /// Covered less than this, a cell is left as it was.
    pub min_coverage: f32,
    pub seed: u32,
    /// The part's own filament; 0 for no mix steps.
    pub base: u8,
    /// The nozzle the grain was chosen for; 0 for the printer's.
    pub nozzle: f32,
    /// How large the part is printed.
    pub scale: f32,
}

impl Default for Params {
    fn default() -> Self {
        Params {
            grain: 1.0,
            min_grain: 0.6,
            min_grain_top: 0.8,
            flat_cos: 0.866,
            steps: 4,
            low_pass: 1.5,
            min_coverage: 0.02,
            seed: 0,
            base: 0,
            nozzle: 0.0,
            scale: 1.0,
        }
    }
}

/// The grain a nozzle prints cleanly on walls, and on tops
/// (`airbrush_floors_for_nozzle`).
pub fn clean_grain(nozzle: f32) -> (f32, f32) {
    if nozzle <= 0.0 || (nozzle - NOZZLE).abs() < 1e-4 {
        return (0.6, 0.8);
    }
    let k = nozzle / NOZZLE;
    (MIN_GRAIN.max(0.6 * k), MIN_GRAIN.max(0.8 * k))
}

/// A number as C++ streams it: six figures, as `%g`.
pub(super) fn general(value: f32) -> String {
    if value == 0.0 {
        return "0".into();
    }
    let text = format!("{:.5e}", f64::from(value));
    let (figures, power) = text.split_once('e').unwrap_or((&text, "0"));
    let power: i32 = power.parse().unwrap_or(0);
    let trim = |text: &str| {
        if text.contains('.') {
            text.trim_end_matches('0').trim_end_matches('.').to_owned()
        } else {
            text.to_owned()
        }
    };
    if (-4..6).contains(&power) {
        trim(&format!(
            "{:.*}",
            usize::try_from(5 - power).unwrap_or(0),
            f64::from(value)
        ))
    } else {
        let sign = if power < 0 { '-' } else { '+' };
        format!("{}e{sign}{:02}", trim(figures), power.abs())
    }
}

impl Params {
    /// For a grain chosen for a nozzle (`airbrush_apply_nozzle_floors`):
    /// the grain is what was asked for, down to a tenth of a millimetre.
    pub fn for_nozzle(&mut self, printer: f32) {
        let nozzle = if self.nozzle > 0.0 {
            self.nozzle
        } else {
            printer
        };
        self.min_grain = MIN_GRAIN;
        self.min_grain_top = clean_grain(nozzle).1;
    }

    /// As the reference writes them.
    pub(super) fn written(&self) -> String {
        let mut out = format!(
            "grain={};wall_min={};top_min={};flat_cos={};steps={};low={};min_cov={};seed={};base={}",
            general(self.grain),
            general(self.min_grain),
            general(self.min_grain_top),
            general(self.flat_cos),
            self.steps,
            general(self.low_pass),
            general(self.min_coverage),
            self.seed,
            self.base
        );
        if self.nozzle > 0.0 {
            out += &format!(";nozzle={}", general(self.nozzle));
        }
        if self.scale != 1.0 {
            out += &format!(";pscale={}", general(self.scale));
        }
        out
    }

    /// Read back; none for nothing known or a figure that cannot be one.
    pub(super) fn read(text: &str) -> Option<Params> {
        let mut p = Params::default();
        let mut any = false;
        for item in text.split(';') {
            let Some((key, value)) = item.split_once('=') else {
                continue;
            };
            let value = value.trim();
            let number = || value.parse::<f32>().ok().filter(|v| v.is_finite());
            match key {
                "grain" => p.grain = number()?,
                "wall_min" => p.min_grain = number()?,
                "top_min" => p.min_grain_top = number()?,
                "flat_cos" => p.flat_cos = number()?,
                "steps" => p.steps = value.parse().ok()?,
                "low" => p.low_pass = number()?,
                "min_cov" => p.min_coverage = number()?,
                "seed" => p.seed = value.parse().ok()?,
                "base" => p.base = value.parse().ok()?,
                "nozzle" => p.nozzle = number()?,
                "pscale" => p.scale = number()?,
                _ => continue,
            }
            any = true;
        }
        let sound = p.grain > 0.05
            && p.grain < 50.0
            && p.min_grain >= 0.0
            && p.min_grain_top >= 0.0
            && p.flat_cos > 0.0
            && p.flat_cos <= 1.0
            && p.steps <= 64
            && p.low_pass >= 0.0
            && (0.0..=5.0).contains(&p.nozzle)
            && p.scale > 1e-4
            && p.scale < 1e4;
        (any && sound).then_some(p)
    }
}

/// What a bake came to (`AirbrushBakeStats`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    /// Leaves given a filament, and of those how many a mixed one.
    pub sprayed: usize,
    pub mixed: usize,
    /// Leaves that kept what another tool painted since the last bake.
    pub kept: usize,
    /// The cells of the grain, and those covered enough to read as a tone.
    pub cells: usize,
    pub tone: usize,
}

/// A bake's paint, and the record of it for the field.
#[derive(Clone, Debug)]
pub struct Baked {
    pub paint: Codes,
    pub record: Record,
    pub stats: Stats,
}

/// Which cell of the grain a leaf is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
struct Grain {
    facing: u8,
    flat: bool,
    i: i64,
    j: i64,
}

#[derive(Clone, Copy, Debug)]
struct Leaf {
    weights: Weights,
    /// What it is painted without the airbrush.
    under: u8,
    grain: Grain,
    /// Where it is along the axis its cell faces.
    depth: f32,
}

#[derive(Clone, Copy, Debug, Default)]
struct Cell {
    sum: [u32; MAX_SLOTS],
    n: u32,
    painted: bool,
    /// From where to where along its axis it has colour.
    reach: Option<[f32; 2]>,
    /// The filament the cell is given, and whether that is a mix step.
    given: Option<u8>,
    mixed: bool,
}

impl Cell {
    fn covered(&self) -> [f32; MAX_SLOTS] {
        self.sum.map(|sum| sum as f32 / (255.0 * self.n as f32))
    }

    /// Whether a surface at `depth` is the one with its colour, and not one
    /// before or behind it that faces the same way. The reference does not
    /// ask, and gives a wall inside a part the specks of the wall outside.
    fn reaches(&self, depth: f32, grain: f32) -> bool {
        (self.reach)
            .is_some_and(|[low, high]| depth >= low - 2.0 * grain && depth <= high + 2.0 * grain)
    }
}

fn middle([a, b, c]: [V3; 3]) -> V3 {
    add(add(a, b), c).map(|v| v / 3.0)
}

/// The painted pieces of one triangle, to find a point in.
struct Pieces(Vec<([V3; 3], u8)>);

impl Pieces {
    fn of(text: Option<&str>, corners: [V3; 3]) -> Pieces {
        let mut pieces = text
            .and_then(|text| code::pieces(text, corners))
            .unwrap_or_default();
        pieces.retain(|(_, state)| *state != 0);
        pieces.sort_by_key(|(_, state)| *state);
        Pieces(pieces)
    }

    /// The area of the smallest of them (`finest_area`).
    fn finest(&self) -> Option<f32> {
        self.0
            .iter()
            .map(|(corners, _)| area(*corners))
            .filter(|area| *area > 0.0)
            .reduce(f32::min)
    }

    /// What a point is painted with, 0 for nothing (`ExistingPaint::at`).
    fn at(&self, p: V3) -> u8 {
        let mut nearest = (1e-3_f32, 0);
        for ([a, b, c], state) in &self.0 {
            let (v0, v1, v2) = (sub(*b, *a), sub(*c, *a), sub(p, *a));
            let (d00, d01, d11) = (dot(v0, v0), dot(v0, v1), dot(v1, v1));
            let (d20, d21) = (dot(v2, v0), dot(v2, v1));
            let det = d00 * d11 - d01 * d01;
            if det == 0.0 {
                continue;
            }
            let v = (d11 * d20 - d01 * d21) / det;
            let w = (d00 * d21 - d01 * d20) / det;
            let off = (-(1.0 - v - w)).max(-v).max(-w).max(0.0);
            if off <= 1e-4 {
                return *state;
            }
            if off < nearest.0 {
                nearest = (off, *state);
            }
        }
        nearest.1
    }
}

fn area([a, b, c]: [V3; 3]) -> f32 {
    0.5 * length(super::cross(sub(b, a), sub(c, a)))
}

type Listed<'a> = FxHashMap<u32, &'a str>;

fn listed(codes: &[(u32, String)]) -> Listed<'_> {
    codes
        .iter()
        .map(|(at, text)| (*at, text.as_str()))
        .collect()
}

/// A paint with the triangles `owned` as `other` has them
/// (`replace_owned`).
pub(super) fn with_owned(paint: &[(u32, String)], owned: &[u32], other: &[(u32, String)]) -> Codes {
    let owned: FxHashSet<u32> = owned.iter().copied().collect();
    let mut out: Codes = (paint.iter())
        .filter(|(at, _)| !owned.contains(at))
        .chain(other.iter().filter(|(at, _)| owned.contains(at)))
        .cloned()
        .collect();
    out.sort_unstable_by_key(|(at, _)| *at);
    out
}

/// What the last bake left, out of the paint as it is now
/// (`airbrush_previous_bake`): None where that cannot be told, which is
/// when a file of an older version has been painted on since.
pub(super) fn last_bake(record: &Record, paint: &[(u32, String)]) -> Option<Codes> {
    if record.baked_known {
        return Some(with_owned(paint, &record.owned, &record.baked));
    }
    (record.paint_hash == paint_hash(paint)).then(|| paint.to_vec())
}

/// Whether other tools have painted since on what the airbrush made
/// (`airbrush_has_touchups`).
pub fn touched_up(field: &Field, mesh: &Mesh, paint: &[(u32, String)]) -> bool {
    let record = &field.record;
    if record.facets == 0 || record.facets as usize != mesh.triangles.len() {
        return false;
    }
    last_bake(record, paint).is_none_or(|before| before != paint)
}

/// How a grain's cell is given a filament.
struct Chooser<'a> {
    params: Params,
    slots: &'a [u8],
    ladder: Option<&'a Ladder<'a>>,
    grain: f32,
}

impl Chooser<'_> {
    /// The mix step for the tone round a cell: its slot, how much of it the
    /// step is, and the filament.
    fn step(&self, key: Grain, cells: &FxHashMap<Grain, Cell>) -> Option<(usize, f32, u8)> {
        let ladder = self.ladder?;
        let (steps, n) = (self.params.steps, self.slots.len());
        if key.flat || steps < 2 || self.params.base == 0 || cells[&key].painted {
            return None;
        }
        let round = ((self.params.low_pass / self.grain).round() as i64).max(1);
        let mut low = [0.0_f32; MAX_SLOTS];
        let mut count = 0.0_f32;
        for dj in -round..=round {
            for di in -round..=round {
                let beside = Grain {
                    i: key.i + di,
                    j: key.j + dj,
                    ..key
                };
                if let Some(cell) = cells.get(&beside) {
                    for (low, covered) in low.iter_mut().zip(cell.covered()) {
                        *low += covered;
                    }
                    count += 1.0;
                }
            }
        }
        let low = low.map(|low| low / count.max(1.0));
        let mut most = 0;
        for at in 1..n {
            if low[at] > low[most] {
                most = at;
            }
        }
        let step = ((low[most] * steps as f32).round() as u32).min(steps);
        if step == 0 || step == steps {
            return None;
        }
        let filament = ladder(self.params.base, self.slots[most], step, steps)?;
        Some((most, step as f32 / steps as f32, filament))
    }

    /// Pure specks of each slot, then the mix step, then nothing, against
    /// the noise.
    fn choose(&self, key: Grain, cells: &FxHashMap<Grain, Cell>) -> Option<(u8, bool)> {
        let n = self.slots.len();
        let covered = cells[&key].covered();
        let total = covered[..n].iter().sum::<f32>().min(1.0);
        if total < self.params.min_coverage {
            return None;
        }
        let step = self.step(key, cells);
        let mixed = step.map_or(0.0, |(most, share, _)| {
            let others: f32 = (0..n).filter(|at| *at != most).map(|at| covered[at]).sum();
            (covered[most] / share)
                .min((1.0 - total) / (1.0 - share))
                .min((1.0 - others).max(0.0))
                .max(0.0)
        });
        let seed = hash(self.params.seed, u32::from(key.facing), u32::from(key.flat));
        let t = threshold(key.i, key.j, seed);
        let mut sum = 0.0;
        for (at, (covered, filament)) in covered.iter().zip(self.slots).enumerate() {
            sum += match step {
                Some((most, share, _)) if most == at => (covered - mixed * share).max(0.0),
                _ => *covered,
            };
            if t < sum {
                return Some((*filament, false));
            }
        }
        let (_, _, filament) = step?;
        (t < sum + mixed).then_some((filament, true))
    }
}

/// Bakes a field over a mesh (`airbrush_bake`, `run_bake_job`). `paint` is
/// the part's paint now, the last bake's specks in it.
///
/// What other tools painted since the last bake stays, but where the spray
/// itself has changed and `sprayed` says there are strokes since then. With
/// `reset` ("Reset to spray") it goes where the airbrush has a say.
///
/// None when what the last bake made cannot be told from the rest of the
/// paint: the mesh is another, or the file does not say and was painted on
/// since. `reset` bakes it all the same.
pub fn bake(
    mesh: &Mesh,
    field: &Field,
    paint: &[(u32, String)],
    params: &Params,
    ladder: Option<&Ladder<'_>>,
    sprayed: bool,
    reset: bool,
) -> Option<Baked> {
    let n = mesh.triangles.len();
    let record = &field.record;
    let recorded = record.facets != 0 && record.facets as usize == n;
    // Its specks are of another mesh and cannot be found in the paint.
    if record.facets != 0 && !recorded && !reset {
        return None;
    }
    // The paint as it would be without the airbrush.
    let base = if recorded {
        with_owned(paint, &record.owned, &record.under)
    } else {
        paint.to_vec()
    };
    let before = if recorded && !reset {
        Some(last_bake(record, paint)?)
    } else {
        None
    };
    let touched = before
        .as_deref()
        .map(|before| TouchUps { before, now: paint });
    Some(bake_over(
        mesh, field, &base, params, ladder, touched, sprayed,
    ))
}

/// What other tools painted since the last bake: the paint as that left it,
/// and as it is (`TouchUps`).
#[derive(Clone, Copy)]
pub(super) struct TouchUps<'a> {
    pub before: &'a [(u32, String)],
    pub now: &'a [(u32, String)],
}

/// [`bake`] over `base`, the paint without the airbrush.
pub(super) fn bake_over(
    mesh: &Mesh,
    field: &Field,
    base: &[(u32, String)],
    params: &Params,
    ladder: Option<&Ladder<'_>>,
    touched: Option<TouchUps<'_>>,
    sprayed: bool,
) -> Baked {
    let n = mesh.triangles.len();
    // Lengths are as printed; the mesh may be printed larger or smaller.
    let mut params = *params;
    if params.scale != 1.0 && params.scale > 0.0 {
        let shrink = 1.0 / params.scale;
        params.grain *= shrink;
        params.min_grain *= shrink;
        params.low_pass *= shrink;
    }
    let grain = params.grain.max(0.05).max(params.min_grain);

    // The way each triangle faces, and how often it is halved for leaves a
    // quarter of the grain across.
    let faces: Vec<(Option<u8>, bool)> = (0..n)
        .map(|at| {
            let normal = face_normal(mesh.triangle(at));
            (facing_of(normal), normal[2].abs() >= params.flat_cos)
        })
        .collect();
    let depth_for = |at: usize, side: f32| -> u32 {
        let [a, b, c] = mesh.triangle(at);
        let longest = length(sub(b, a))
            .max(length(sub(c, b)))
            .max(length(sub(a, c)));
        if longest > side {
            let halvings = (f64::from(longest) / f64::from(side)).log2().ceil();
            (halvings as u32).min(MAX_DEPTH)
        } else {
            0
        }
    };
    let mut leaf = 0.25_f32;
    let mut depth: Vec<u32> = Vec::new();
    for _ in 0..8 {
        depth = (0..n).map(|at| depth_for(at, grain * leaf)).collect();
        if depth.iter().map(|d| 1_usize << (2 * d)).sum::<usize>() <= MAX_LEAVES {
            break;
        }
        leaf *= 1.5;
    }

    let base_of = listed(base);
    let grain_at = |p: V3, facing: u8, flat: bool| -> Grain {
        let q: [f64; 3] = std::array::from_fn(|a| f64::from(p[a]) - field.origin[a]);
        // Across the surface: a wall's other level axis and up.
        let (u, v) = match facing / 2 {
            0 => (q[1], q[2]),
            1 => (q[0], q[2]),
            _ => (q[0], q[1]),
        };
        let side = f64::from(grain);
        Grain {
            facing,
            flat,
            i: (u / side).floor() as i64,
            j: (v / side).floor() as i64,
        }
    };

    // The field at every leaf of the triangles it reaches.
    let mut leaves: Vec<Vec<Leaf>> = (0..n)
        .into_par_iter()
        .map(|at| {
            let (Some(facing), flat) = faces[at] else {
                return Vec::new();
            };
            let mut cut = Vec::with_capacity(1 << (2 * depth[at]));
            code::cut_evenly(mesh.triangle(at), depth[at], &mut cut);
            let mut met = false;
            let mut out: Vec<Leaf> = (cut.iter())
                .map(|corners| {
                    let p = middle(*corners);
                    let weights = field.sample(p.map(f64::from), facing);
                    met |= weights.is_some_and(|weights| weights != [0; MAX_SLOTS]);
                    Leaf {
                        weights: weights.unwrap_or_default(),
                        under: 0,
                        grain: grain_at(p, facing, flat),
                        depth: p[usize::from(facing / 2)],
                    }
                })
                .collect();
            if !met {
                return Vec::new();
            }
            if let Some(text) = base_of.get(&(at as u32)) {
                let pieces = Pieces::of(Some(text), mesh.triangle(at));
                for (leaf, corners) in out.iter_mut().zip(&cut) {
                    leaf.under = pieces.at(middle(*corners));
                }
            }
            out
        })
        .collect();

    // Each cell's mean.
    let mut cells: FxHashMap<Grain, Cell> = FxHashMap::default();
    for leaf in leaves.iter().flatten() {
        let cell = cells.entry(leaf.grain).or_default();
        for (sum, weight) in cell.sum.iter_mut().zip(leaf.weights) {
            *sum += u32::from(weight);
        }
        cell.n += 1;
        cell.painted |= leaf.under != 0;
        if leaf.weights != [0; MAX_SLOTS] {
            let [low, high] = cell.reach.unwrap_or([leaf.depth; 2]);
            cell.reach = Some([low.min(leaf.depth), high.max(leaf.depth)]);
        }
    }
    let mut stats = Stats {
        cells: cells.len(),
        ..Stats::default()
    };
    let chooser = Chooser {
        params,
        slots: field.slots(),
        ladder,
        grain,
    };
    let given: Vec<(Grain, Option<(u8, bool)>)> = cells
        .par_iter()
        .map(|(key, _)| (*key, chooser.choose(*key, &cells)))
        .collect();
    for (key, given) in given {
        if let Some(cell) = cells.get_mut(&key) {
            let total: f32 = cell.covered().iter().sum();
            stats.tone += usize::from(total.min(1.0) > TONE_COVERAGE);
            if let Some((filament, mixed)) = given {
                (cell.given, cell.mixed) = (Some(filament), mixed);
            }
        }
    }

    // A triangle the field does not reach may share a cell with one it
    // does: it takes the cell's filament too, so that no speck stops short
    // at an edge.
    let shared: Vec<(usize, Vec<Leaf>)> = (0..n)
        .into_par_iter()
        .filter(|at| leaves[*at].is_empty())
        .filter_map(|at| {
            let (Some(facing), flat) = faces[at] else {
                return None;
            };
            let corners = mesh.triangle(at);
            let ends = corners.map(|p| grain_at(p, facing, flat));
            let span = |of: fn(&Grain) -> i64| {
                let low = ends.iter().map(of).min().unwrap_or(0);
                let high = ends.iter().map(of).max().unwrap_or(0);
                low..=high
            };
            let [low, high] = {
                let [a, b, c] = corners.map(|p| p[usize::from(facing / 2)]);
                [a.min(b).min(c), a.max(b).max(c)]
            };
            let given = |i, j| {
                let key = Grain { facing, flat, i, j };
                (cells.get(&key)).is_some_and(|cell| {
                    let near = cell.reach.is_some_and(|[from, to]| {
                        low <= to + 2.0 * grain && high >= from - 2.0 * grain
                    });
                    cell.given.is_some() && near
                })
            };
            if !span(|g| g.j).any(|j| span(|g| g.i).any(|i| given(i, j))) {
                return None;
            }
            let pieces = Pieces::of(base_of.get(&(at as u32)).copied(), corners);
            let mut cut = Vec::new();
            code::cut_evenly(corners, depth[at], &mut cut);
            let out = (cut.into_iter())
                .map(|corners| {
                    let p = middle(corners);
                    Leaf {
                        weights: [0; MAX_SLOTS],
                        under: pieces.at(p),
                        grain: grain_at(p, facing, flat),
                        depth: p[usize::from(facing / 2)],
                    }
                })
                .collect();
            Some((at, out))
        })
        .collect();
    for (at, held) in shared {
        leaves[at] = held;
    }

    // Each triangle's paint.
    let before_of = touched.map(|t| listed(t.before)).unwrap_or_default();
    let paint_of = touched.map(|t| listed(t.now)).unwrap_or_default();
    let mut out: BTreeMap<u32, String> = BTreeMap::new();
    let mut made = Record {
        facets: n as u32,
        baked_known: true,
        ..Record::default()
    };
    let own = |code: Option<&&str>| code.map(|text| (*text).to_owned());
    for at in 0..n {
        let index = at as u32;
        let held = &leaves[at];
        let under = own(base_of.get(&index));
        let (was, now) = (before_of.get(&index), paint_of.get(&index));
        if touched.is_some() && was != now {
            // Painted on with another tool since.
            let now_text = own(now);
            let (Some(facing), flat) = faces[at] else {
                out.extend(now_text.map(|text| (index, text)));
                continue;
            };
            let spray = |p: V3| {
                (cells.get(&grain_at(p, facing, flat)))
                    .filter(|cell| cell.reaches(p[usize::from(facing / 2)], grain))
            };
            let touched = Touched::new(mesh.triangle(at), depth[at], was, now, under.as_deref());
            let merged = touched.merge(&spray, sprayed, &mut stats);
            if merged.sprayed || !held.is_empty() {
                made.owned.push(index);
                made.under.extend(under.map(|text| (index, text)));
                let baked = if merged.same && was.is_some() {
                    own(was)
                } else {
                    code::evenly(&merged.pure)
                };
                made.baked.extend(baked.map(|text| (index, text)));
            }
            let paint = if merged.same {
                now_text
            } else {
                code::evenly(&merged.states)
            };
            out.extend(paint.map(|text| (index, text)));
            continue;
        }
        if held.is_empty() {
            out.extend(under.map(|text| (index, text)));
            continue;
        }
        let mut any = false;
        let reached = |leaf: &Leaf| {
            (cells.get(&leaf.grain)).is_some_and(|cell| cell.reaches(leaf.depth, grain))
        };
        let states: Vec<u8> = (held.iter())
            .map(|leaf| match cells.get(&leaf.grain) {
                Some(Cell {
                    given: Some(filament),
                    mixed,
                    ..
                }) if reached(leaf) => {
                    any = true;
                    stats.sprayed += 1;
                    stats.mixed += usize::from(*mixed);
                    *filament
                }
                _ => leaf.under,
            })
            .collect();
        // One it reaches and gives nothing keeps its paint as it is, and is
        // the airbrush's too, so that what is painted there later is known.
        let baked = if any {
            code::evenly(&states)
        } else {
            under.clone()
        };
        made.owned.push(index);
        made.under.extend(under.map(|text| (index, text)));
        made.baked
            .extend(baked.iter().map(|text| (index, text.clone())));
        out.extend(baked.map(|text| (index, text)));
    }
    let paint: Codes = out.into_iter().collect();
    made.paint_hash = paint_hash(&paint);
    Baked {
        paint,
        record: made,
        stats,
    }
}

/// A triangle other tools painted on since the last bake.
struct Touched {
    /// Its leaves, at least as fine as what was painted, and those of the
    /// bake, `4^shift` of the first in each.
    fine: Vec<[V3; 3]>,
    coarse: Vec<[V3; 3]>,
    shift: u32,
    was: Pieces,
    now: Pieces,
    under: Pieces,
}

/// What became of it.
struct Merged {
    /// As the airbrush alone would have it, and with the touch-ups.
    pure: Vec<u8>,
    states: Vec<u8>,
    /// Whether the airbrush gives any of it a filament.
    sprayed: bool,
    /// Whether the spray is what it was.
    same: bool,
}

impl Touched {
    fn new(
        corners: [V3; 3],
        depth: u32,
        was: Option<&&str>,
        now: Option<&&str>,
        under: Option<&str>,
    ) -> Touched {
        let now = Pieces::of(now.copied(), corners);
        let whole = area(corners);
        let mut fine_depth = depth;
        if let Some(finest) = now.finest()
            && whole > finest
        {
            let wanted = (0.5 * (f64::from(whole) / f64::from(finest)).log2() - 1e-3).ceil();
            // No finer than two more halvings, nor past six in all.
            fine_depth = depth.max((wanted as u32).min(depth + 2).min(6));
        }
        let (mut fine, mut coarse) = (Vec::new(), Vec::new());
        code::cut_evenly(corners, fine_depth, &mut fine);
        code::cut_evenly(corners, depth, &mut coarse);
        Touched {
            fine,
            coarse,
            shift: fine_depth - depth,
            was: Pieces::of(was.copied(), corners),
            now,
            under: Pieces::of(under, corners),
        }
    }

    fn merge<'a>(
        &self,
        spray: &dyn Fn(V3) -> Option<&'a Cell>,
        newer: bool,
        stats: &mut Stats,
    ) -> Merged {
        let mut out = Merged {
            pure: Vec::with_capacity(self.fine.len()),
            states: Vec::with_capacity(self.fine.len()),
            sprayed: false,
            same: true,
        };
        for (index, corners) in self.fine.iter().enumerate() {
            let p = middle(*corners);
            // The airbrush decides on its own leaves.
            let own = middle(self.coarse[index >> (2 * self.shift)]);
            let given = spray(own).and_then(|cell| cell.given.map(|f| (f, cell.mixed)));
            let new = given.map_or_else(|| self.under.at(own), |(filament, _)| filament);
            let (was, now) = (self.was.at(p), self.now.at(p));
            if let Some((_, mixed)) = given {
                out.sprayed = true;
                stats.sprayed += 1;
                stats.mixed += usize::from(mixed);
            }
            out.same &= new == was;
            out.pure.push(new);
            // Newer spray goes over a touch-up where it changed.
            let spray_wins = newer && given.is_some() && new != was;
            out.states.push(if now == was || spray_wins {
                new
            } else {
                stats.kept += 1;
                now
            });
        }
        out
    }
}
