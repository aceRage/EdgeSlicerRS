//! "Airbrush" of "Color Painting", its "Spray" (and in [`fill`] its
//! "Gradient" and "Pattern")
//! (GLGizmoMmuSegmentationAirbrush.cpp): the colour is laid on a field of
//! the part's own (`edge_mesh::airbrush`), shown over the object as it is
//! sprayed, and baked into specks of filament when the button is let go.
//! The field and its paint go into the model together, as one step.
//!
//! The reference bakes beside its window; here the whole session is beside
//! the page, so the event that lets go bakes, and what is sprayed meanwhile
//! waits its turn.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use edge_config::mixed::{Mixed, Row, Turns};
use edge_engine::{
    Sprayed,
    airbrush::{self, Dab, Dabs, Field, Hit, Params, Stroke, Surface, TONE_COVERAGE},
};

use super::*;
use crate::api::i18n;

mod cost;
mod fill;

/// Set on a block's part where the block is of what is being sprayed.
pub const OVERLAY: u32 = 1 << 31;

/// The steps of a mix, "Mix steps on walls" on (`AIRBRUSH_DEFAULT_MIX_STEPS`).
const STEPS: u32 = 4;

/// The panel's settings (`BrushSettings`), each within its limits.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Air {
    radius: f32,
    hardness: f32,
    flow: f32,
    grain: f32,
    mix: bool,
    seed: u32,
    /// 0 for the printer's.
    nozzle: f32,
}

impl Air {
    fn of(value: Option<&Value>) -> Result<Air, String> {
        let value = value.ok_or("brush was not given")?;
        let number = |key: &str, low: f64, high: f64| -> Result<f32, String> {
            (value.get(key).and_then(Value::as_f64))
                .map(|number| number.clamp(low, high) as f32)
                .ok_or_else(|| format!("brush {key} was not given"))
        };
        let nozzle = number("nozzle", 0.0, 2.0)?;
        Ok(Air {
            radius: number("radius", 0.5, 25.0)?,
            hardness: number("hardness", 0.0, 1.0)?,
            flow: number("flow", 0.01, 1.0)?,
            grain: number("grain", 0.1, 3.0)?,
            mix: value.get("mix").and_then(Value::as_bool).unwrap_or(true),
            seed: number("seed", 0.0, 999_999.0)? as u32,
            nozzle: if nozzle > 0.0 { nozzle.max(0.1) } else { 0.0 },
        })
    }

    fn params(&self) -> Params {
        Params {
            grain: self.grain,
            steps: if self.mix { STEPS } else { 0 },
            seed: self.seed,
            nozzle: self.nozzle,
            ..Params::default()
        }
    }
}

/// A part's field with what was sprayed since its last bake
/// (`AirbrushState::Part`).
struct Working {
    field: Field,
    /// The cells sprayed since, in blocks, each with its number.
    blocks: HashMap<u64, (u32, BTreeSet<u64>)>,
    dirty: BTreeSet<u64>,
    /// Why its last bake could not be made.
    stuck: Option<&'static str>,
}

impl Working {
    fn of(field: Field) -> Working {
        Working {
            field,
            blocks: HashMap::new(),
            dirty: BTreeSet::new(),
            stuck: None,
        }
    }

    /// Cells that were sprayed.
    fn touch(&mut self, cells: Vec<u64>) {
        for key in cells {
            let block = airbrush::block_of(key);
            let next = self.blocks.len() as u32;
            let (_, held) = (self.blocks.entry(block)).or_insert_with(|| (next, BTreeSet::new()));
            held.insert(key);
            self.dirty.insert(block);
        }
    }
}

/// The button held.
struct Spraying {
    part: usize,
    dabs: Dabs,
    stroke: Stroke,
    air: Air,
    /// The radius in the part's own millimetres.
    radius: f32,
}

/// What of the Airbrush is not yet in the model.
#[derive(Default)]
pub(super) struct Spray {
    held: Option<Spraying>,
    filling: Option<fill::Filling>,
    working: BTreeMap<usize, Working>,
    surfaces: HashMap<usize, Arc<Surface>>,
}

impl Spray {
    pub(super) fn is_idle(&self) -> bool {
        self.held.is_none() && self.filling.is_none() && self.working.is_empty()
    }
}

/// How much larger a part is printed than it is.
fn scale_of(world: &Affine) -> f32 {
    let [a, b, c] = world.m;
    let det = a[0] * (b[1] * c[2] - b[2] * c[1]) - a[1] * (b[0] * c[2] - b[2] * c[0])
        + a[2] * (b[0] * c[1] - b[1] * c[0]);
    let scale = det.abs().cbrt() as f32;
    if scale <= 0.0 || (scale - 1.0).abs() < 1e-5 {
        1.0
    } else {
        scale
    }
}

/// The share of the second of a pair in a mixed filament, percent; none for
/// one that is not a step between two (`ladder_rows`). The reference takes
/// a gradient from one to the other for an even step; not followed.
fn share(row: &Row) -> Option<i32> {
    if row.turns == Turns::Picture || row.ids.len() > 2 || row.gradient {
        return None;
    }
    let turns: Vec<&String> = row.pattern.iter().flatten().collect();
    if turns.is_empty() {
        return Some(row.mix_b);
    }
    let second = turns.iter().filter(|turn| turn.as_str() == "2").count();
    Some((100.0 * second as f64 / turns.len() as f64).round() as i32)
}

/// The project's mixed filament nearest `step` of `steps` from `a` to `b`,
/// nearer than a quarter of a step (`pick_ladder`).
fn step_of(mixed: &Mixed, a: u8, b: u8, step: u32, steps: u32) -> Option<u8> {
    if a == b {
        return None;
    }
    let (a, b) = (usize::from(a), usize::from(b));
    let wanted = 100.0 * f64::from(step) / f64::from(steps);
    let mut best = None;
    let mut off = 25.0 / f64::from(steps);
    for (number, row) in mixed.numbered() {
        let Some(second) = share(row) else { continue };
        let second = match (row.a, row.b) {
            pair if pair == (a, b) => second,
            pair if pair == (b, a) => 100 - second,
            _ => continue,
        };
        let away = (f64::from(second) - wanted).abs();
        if away < off
            && let Ok(number) = u8::try_from(number)
        {
            (best, off) = (Some(number), away);
        }
    }
    best
}

/// Which parts a bake is of, and how.
#[derive(Clone, Copy, PartialEq)]
enum Of {
    /// Those sprayed on.
    Sprayed,
    /// All that have a field, with these settings.
    All(Air),
    /// "Reset to spray": those touched up, or stuck.
    Touched,
}

impl Painter {
    fn surface(&mut self, index: usize) -> Arc<Surface> {
        let part = &self.parts[index];
        (self.spray.surfaces.entry(index))
            .or_insert_with(|| Arc::new(Surface::new(part.mesh.clone(), part.tree.clone())))
            .clone()
    }

    /// What the model holds of a part: its paint, and its field.
    fn kept(&self, index: usize) -> (airbrush::Codes, Option<Arc<Field>>) {
        let id = self.parts[index].id;
        let at = self.shape.part_ids().iter().position(|held| *held == id);
        at.map_or_else(Default::default, |at| {
            let part = &self.shape.parts()[at];
            (part.paint_codes(PaintKind::Color), part.airbrush().cloned())
        })
    }

    /// A part's field to lay colour on, first as the model has it.
    fn work(&mut self, index: usize) -> &mut Working {
        if !self.spray.working.contains_key(&index) {
            let field = (self.kept(index).1).map_or_else(Field::default, |field| (*field).clone());
            self.spray.working.insert(index, Working::of(field));
        }
        (self.spray.working.entry(index)).or_insert_with(|| Working::of(Field::default()))
    }

    /// Where a line of sight meets the part held, or any, with the way back
    /// to the eye.
    fn aim(&self, worlds: &[Affine], met: &Met, eye: [f64; 3]) -> Hit {
        let back = worlds[met.part].inverse();
        let eye = back.map_or(met.point, |back| back.apply64(eye));
        let way: [f64; 3] = std::array::from_fn(|axis| eye[axis] - met.point[axis]);
        let far = way.iter().map(|v| v * v).sum::<f64>().sqrt();
        Hit {
            at: to32(met.point),
            facing: if far > 0.0 {
                to32(way.map(|v| v / far))
            } else {
                [0.0; 3]
            },
        }
    }

    /// Lays dabs down (`apply_dabs`).
    fn lay(&mut self, hits: &[Hit]) {
        let Some(index) = self.spray.held.as_ref().map(|held| held.part) else {
            return;
        };
        let surface = self.surface(index);
        let (Some(held), Some(working)) =
            (&mut self.spray.held, self.spray.working.get_mut(&index))
        else {
            return;
        };
        for hit in hits {
            let dab = Dab {
                at: hit.at,
                radius: held.radius,
                hardness: held.air.hardness,
                flow: held.air.flow,
                facing: hit.facing,
            };
            let changed = working.field.dab(&surface, &mut held.stroke, &dab);
            working.touch(changed);
        }
    }

    /// The button went down (`airbrush_press`): null where it missed.
    pub(super) fn spray_press(
        &mut self,
        args: &Value,
        worlds: &[Affine],
        met: Option<Met>,
        eye: [f64; 3],
        t: f64,
    ) -> Result<Value, String> {
        let state = u8::try_from(whole(args, "state")?).map_err(|_| "state is too high")?;
        if self.kind != PaintKind::Color || state > self.max_state {
            return Err(format!("state {state} is not one this tool paints"));
        }
        let air = Air::of(args.get("brush"))?;
        let Some(met) = met else {
            return Ok(Value::Null);
        };
        let index = met.part;
        let working = self.work(index);
        let slot = match state {
            0 => None,
            filament => match working.field.slot(filament) {
                Some(slot) => Some(slot),
                None => {
                    if working.blocks.is_empty() {
                        self.spray.working.remove(&index);
                    }
                    return Err(i18n::fill(
                        &i18n::tr(
                            "The airbrush sprays at most %1% different filaments per part. Erase one of them first, or pick a filament this part already uses.",
                        ),
                        &[&airbrush::MAX_SLOTS.to_string()],
                    ));
                }
            },
        };
        if working.field.params().is_none() {
            working.field.set_params(&air.params());
        }
        let hit = self.aim(worlds, &met, eye);
        let (dabs, first) = Dabs::press(hit, t);
        self.spray.held = Some(Spraying {
            part: index,
            dabs,
            stroke: Stroke::new(slot),
            air,
            radius: air.radius / scale_of(&worlds[index]),
        });
        self.lay(&first);
        Ok(json!({
            "part": index,
            "filament": self.parts[index].filament,
            "slots": self.spray.working[&index].field.slots(),
        }))
    }

    /// The pointer moved with the button held (`airbrush_drag`): off the
    /// part sprayed, the stroke waits.
    pub(super) fn spray_move(
        &mut self,
        worlds: &[Affine],
        met: Option<Met>,
        eye: [f64; 3],
        t: f64,
    ) {
        let Some(met) = met else { return };
        let hit = self.aim(worlds, &met, eye);
        let Some(held) = &mut self.spray.held else {
            return;
        };
        if held.part == met.part {
            let dabs = held.dabs.moved(hit, t, held.radius);
            self.lay(&dabs);
        }
    }

    /// Time went by with the button held.
    pub(super) fn spray_hold(&mut self, t: f64) {
        if let Some(held) = &mut self.spray.held {
            let dabs = held.dabs.held(t);
            self.lay(&dabs);
        }
    }

    /// Esc (`airbrush_cancel_pending`), or "Discard spray": what was
    /// sprayed since the last bake goes.
    pub(super) fn spray_drop(&mut self) {
        self.spray.held = None;
        self.spray.filling = None;
        self.spray.working.clear();
    }

    /// Bakes (`airbrush_start_bake`): each part's new paint and field, for
    /// the model. What could not be baked stays, and says why.
    fn spray_bake(
        &mut self,
        of: Of,
        worlds: &[Affine],
        printer: f32,
        mixed: &Mixed,
    ) -> (Vec<Sprayed>, Value) {
        self.spray.held = None;
        let mut out = Vec::new();
        let mut stats = airbrush::Stats::default();
        for (index, world) in worlds.iter().enumerate() {
            let (codes, field) = self.kept(index);
            let mesh = self.parts[index].mesh.clone();
            let working = self.spray.working.get(&index);
            let stuck = working.is_some_and(|working| working.stuck.is_some());
            let mut field = match (working, field) {
                (Some(working), _) => working.field.clone(),
                (None, Some(field)) if of != Of::Sprayed => (*field).clone(),
                _ => continue,
            };
            let reset = of == Of::Touched;
            if reset && !stuck && !airbrush::touched_up(&field, &mesh, &codes) {
                continue;
            }
            if of == Of::Sprayed && stuck && working.is_some_and(|w| w.blocks.is_empty()) {
                continue;
            }
            let mut params = match of {
                Of::All(air) => air.params(),
                _ => field.params().unwrap_or_default(),
            };
            params.base = u8::try_from(self.parts[index].filament).unwrap_or(0);
            params.scale = scale_of(world);
            params.for_nozzle(printer);
            let ladder = |a, b, step, steps| step_of(mixed, a, b, step, steps);
            let sprayed = working.is_some_and(|working| !working.blocks.is_empty());
            field.attach(&mesh);
            let baked = airbrush::bake(
                &mesh,
                &field,
                &codes,
                &params,
                (params.steps >= 2).then_some(&ladder),
                sprayed,
                reset,
            );
            let Some(baked) = baked else {
                let other_mesh = field.record.facets as usize != mesh.triangles.len();
                let why = if other_mesh { "mesh" } else { "paint" };
                let working = (self.spray.working.entry(index)).or_insert(Working::of(field));
                working.stuck = Some(why);
                continue;
            };
            stats.cells += baked.stats.cells;
            stats.tone += baked.stats.tone;
            field.set_params(&params);
            field.record = baked.record;
            self.spray.working.remove(&index);
            out.push(Sprayed {
                part: self.parts[index].id,
                codes: baked.paint,
                field: (!field.is_empty()).then(|| Arc::new(field)),
            });
        }
        // How much of it is covered enough to read as a tone.
        let said = json!({
            "tone": if stats.cells > 0 { json!((100.0 * stats.tone as f64 / stats.cells as f64).round()) } else { Value::Null },
            "above": (100.0 * f64::from(TONE_COVERAGE)).round(),
        });
        (out, said)
    }

    /// What the panel shows of the parts' fields: the settings of the first
    /// (`airbrush_sync_from_model`), whether other tools painted on what was
    /// sprayed, and what waits for an answer.
    pub(super) fn spray_state(&self) -> Value {
        let mut settings = Value::Null;
        let mut touched = false;
        // Whether "Re-apply last" has one to apply.
        let mut filled = false;
        for index in 0..self.parts.len() {
            let (codes, Some(field)) = self.kept(index) else {
                continue;
            };
            if settings.is_null()
                && let Some(params) = field.params()
            {
                settings = json!({ "grain": tidy(params.grain), "mix": params.steps >= 2, "seed": params.seed, "nozzle": tidy(params.nozzle) });
            }
            touched |= airbrush::touched_up(&field, &self.parts[index].mesh, &codes);
            filled |= field.recipe().is_some();
        }
        let stuck: Vec<&str> = (self.spray.working.values())
            .filter_map(|working| working.stuck)
            .collect();
        json!({ "settings": settings, "touched": touched && stuck.is_empty(), "stuck": stuck.first(), "filled": filled })
    }

    /// The blocks of what is being sprayed that changed, or all: for each
    /// its part (with [`OVERLAY`]), its number and its triangles; the mark
    /// is 0 where nothing is left, else five times the slot and how much is
    /// covered, in quarters.
    pub(super) fn spray_blocks(&mut self, all: bool, body: &mut Vec<u8>) -> usize {
        let mut sent = 0;
        for (index, working) in &mut self.spray.working {
            let dirty = std::mem::take(&mut working.dirty);
            for (key, (number, cells)) in &working.blocks {
                if !all && !dirty.contains(key) {
                    continue;
                }
                sent += 1;
                let which = [*index as u32 | OVERLAY, *number];
                let cells = cells.iter().copied();
                push_squares(body, which, &self.parts[*index], &working.field, cells);
            }
        }
        sent + self.shown_blocks(body)
    }
}

/// A block of cells of a field, as [`Painter::spray_blocks`] says.
fn push_squares(
    body: &mut Vec<u8>,
    which: [u32; 2],
    part: &Painted,
    field: &Field,
    cells: impl Iterator<Item = u64>,
) {
    let squares = field.squares(cells);
    for word in [which[0], which[1], 2 * squares.len() as u32] {
        body.extend_from_slice(&word.to_le_bytes());
    }
    for ([a, b, c, d], filament, level) in squares {
        let slot = (field.slots().iter()).position(|slot| *slot == filament);
        let mark = slot.map_or(0, |slot| 5 * slot as u8 + level);
        push_triangle(body, part.placed([a, b, c]), mark);
        push_triangle(body, part.placed([a, c, d]), mark);
    }
}

/// A figure as it was typed, not as an `f32` holds it.
pub(super) fn tidy(value: f32) -> f64 {
    (f64::from(value) * 1e4).round() / 1e4
}

/// The finest nozzle of a printer, 0 for none (`finest_nozzle`).
fn finest_nozzle(settings: &edge_config::Settings) -> f32 {
    let nozzles = settings.floats("nozzle_diameter").ok().flatten();
    (nozzles.into_iter().flatten().flatten())
        .filter(|nozzle| *nozzle > 0.0)
        .reduce(f64::min)
        .unwrap_or(0.0) as f32
}

impl Session {
    /// The finest nozzle of the project's printer.
    pub(super) fn printer_nozzle(&self, project: u32) -> f32 {
        crate::api::settings::items::global(self, project)
            .map_or(0.0, |(settings, _)| finest_nozzle(&settings))
    }

    /// Lets go, bakes anew with other settings, or resets: the parts' new
    /// paint and fields for the model, and what is said of them.
    pub(super) fn spray_done(
        &self,
        op: &str,
        args: &Value,
        painter: &mut Painter,
        worlds: &[Affine],
        model: &edge_engine::Model,
    ) -> Result<(Vec<Sprayed>, Value), String> {
        let of = match op {
            "spray_settings" => Of::All(Air::of(args.get("brush"))?),
            "spray_reset" => Of::Touched,
            _ => Of::Sprayed,
        };
        let printer = self.printer_nozzle(painter.project);
        let mixed = model.mixed();
        Ok(painter.spray_bake(of, worlds, printer, &mixed))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The steps of a mix are the project's mixed filaments of that pair,
    /// either way round, by share or by pattern; not a gradient, and none
    /// farther than a quarter of a step.
    #[test]
    fn a_mix_step_is_the_nearest_mixed_filament_of_the_pair() {
        let mut quarter = Row::pair(1, 2, 25);
        let mut turned = Row::pair(2, 1, 25);
        let mut half = Row::pair(1, 2, 50);
        assert!(half.set_pattern("1122"));
        let mut gradient = Row::pair(1, 3, 50);
        gradient.gradient = true;
        for (at, row) in [&mut quarter, &mut turned, &mut half, &mut gradient]
            .into_iter()
            .enumerate()
        {
            row.id = at as u64 + 1;
            row.custom = true;
        }
        let mixed = Mixed::parse("", 3).with_rows(vec![quarter, turned, half, gradient]);
        let steps = |a, b| [1, 2, 3].map(|step| step_of(&mixed, a, b, step, 4));
        assert_eq!(steps(1, 2), [Some(4), Some(6), Some(5)]);
        assert_eq!(steps(2, 1), [Some(5), Some(6), Some(4)]);
        assert_eq!((steps(1, 3), steps(1, 1)), ([None; 3], [None; 3]));
        // A third or a fifth of the way, 25 % is just the tolerance off: not
        // that step.
        assert_eq!(
            [3, 5].map(|steps| step_of(&mixed, 1, 2, 1, steps)),
            [None; 2]
        );
    }

    #[test]
    fn the_scale_of_a_turned_and_mirrored_part_is_its_size_alone() {
        let mut world = Affine::IDENTITY;
        assert_eq!(scale_of(&world), 1.0);
        world.m[0] = [0.0, -2.0, 0.0];
        world.m[1] = [-2.0, 0.0, 0.0];
        world.m[2] = [0.0, 0.0, 2.0];
        world.t = [5.0, 1.0, 0.0];
        assert!((scale_of(&world) - 2.0).abs() < 1e-6);
    }
}
