//! "Gradient" and "Pattern" of the Airbrush (`airbrush_fill_press`,
//! `airbrush_fill_drag`, `airbrush_fill_release`): a drag from where a
//! gradient begins to where it ends, or a pattern under the brush or over
//! the whole part. They go into the part's field and are baked with it.
//!
//! What letting go would lay is shown meanwhile in larger cells where it
//! covers much, so that the page keeps up with the pointer; the reference
//! shows the field's own, four times a second.

use edge_engine::airbrush::{Near, Passed, Reach, Recipe, Under, Unfilled};

use super::*;

/// Set on the number of a block of what letting go would lay, beside
/// [`OVERLAY`] on its part.
const SHOWN: u32 = 1 << 30;

/// About how many cells are shown.
const SHOWN_CELLS: f32 = 40_000.0;

/// The button held with "Gradient" or "Pattern".
pub(super) struct Filling {
    part: usize,
    recipe: Recipe,
    reach: Option<Reach>,
    /// A pattern under the brush is laid as it goes.
    passed: Option<Passed>,
    /// Anything else is shown, in blocks of its own.
    shown: Option<Field>,
}

/// Why nothing was laid, in the reference's words.
fn why(unfilled: Unfilled) -> &'static str {
    match unfilled {
        Unfilled::Stops => "a gradient needs at least two stops",
        Unfilled::Filaments => "the field already holds the most filaments it can",
        Unfilled::Direction => "drag across the part to set the gradient's direction",
        Unfilled::Radius => "drag out from the centre to set the radius",
        Unfilled::Height => "the part has no height",
    }
}

/// The way up as printed, in a part's own coordinates (`mesh_up`).
fn up_of(world: &Affine) -> [f32; 3] {
    let [x, y, z] = world.m[2];
    let far = (x * x + y * y + z * z).sqrt();
    if far > 0.0 {
        to32([x / far, y / far, z / far])
    } else {
        [0.0, 0.0, 1.0]
    }
}

impl Painter {
    /// The button went down (`airbrush_fill_press`): null where it missed.
    pub(in crate::api::paint) fn fill_press(
        &mut self,
        args: &Value,
        worlds: &[Affine],
        met: Option<Met>,
        eye: [f64; 3],
    ) -> Result<Value, String> {
        let recipe = Recipe::read(needed(args, "recipe")?).ok_or("recipe was not understood")?;
        let known = |stop: &airbrush::Stop| stop.filament <= self.max_state;
        if self.kind != PaintKind::Color || !recipe.stops.iter().all(known) {
            return Err("recipe has a filament this tool does not paint".into());
        }
        let air = Air::of(args.get("brush"))?;
        let Some(met) = met else {
            return Ok(Value::Null);
        };
        let world = &worlds[met.part];
        let scale = scale_of(world);
        let hit = self.aim(worlds, &met, eye);
        let recipe = Recipe {
            start: hit.at,
            end: hit.at,
            up: up_of(world),
            scale: recipe.scale / scale,
            near: recipe.near.map(|_| Near {
                radius: air.radius / scale,
                hardness: air.hardness,
                facing: hit.facing,
            }),
            ..recipe
        };
        let working = self.work(met.part);
        if working.field.params().is_none() {
            working.field.set_params(&air.params());
        }
        let brushed = recipe.near.is_some() && !recipe.kind.is_gradient();
        self.spray.filling = Some(Filling {
            part: met.part,
            recipe,
            reach: None,
            passed: brushed.then(Passed::default),
            shown: None,
        });
        Ok(self.fill_on())
    }

    /// The pointer moved with the button held (`airbrush_fill_drag`): off
    /// the part, a pattern waits and a gradient ends where it did.
    pub(in crate::api::paint) fn fill_move(
        &mut self,
        worlds: &[Affine],
        met: Option<Met>,
        eye: [f64; 3],
    ) -> Value {
        let held = self.spray.filling.as_ref().map(|filling| filling.part);
        let met = met.filter(|met| held == Some(met.part));
        let hit = met.map(|met| self.aim(worlds, &met, eye));
        let (Some(hit), Some(Filling { recipe, passed, .. })) = (hit, &mut self.spray.filling)
        else {
            return Value::Null;
        };
        if passed.is_some() {
            recipe.start = recipe.end;
            if let Some(near) = &mut recipe.near {
                near.facing = hit.facing;
            }
        }
        recipe.end = hit.at;
        self.fill_on()
    }

    /// Lays a pattern under the brush on from where it was
    /// (`airbrush_stamp_pattern`), or shows what letting go would lay
    /// (`airbrush_update_preview`). The reference stamps the brush along the
    /// way; here the whole way is laid at once.
    fn fill_on(&mut self) -> Value {
        let Some(mut filling) = self.spray.filling.take() else {
            return Value::Null;
        };
        let surface = self.surface(filling.part);
        let filament = self.parts[filling.part].filament;
        let working = self.work(filling.part);
        let mut unfilled = None;
        let slots = if let Some(passed) = &mut filling.passed {
            let under = Under::Before(passed);
            match (working.field).fill(&surface, &filling.recipe, under, &mut filling.reach) {
                Ok(changed) => working.touch(changed),
                Err(error) => unfilled = Some(why(error)),
            }
            working.field.slots().to_vec()
        } else {
            let mut area = surface.area();
            if let Some(near) = &filling.recipe.near {
                let [from, to] = [filling.recipe.start, filling.recipe.end];
                let far = (0..3).map(|at| (to[at] - from[at]).powi(2)).sum::<f32>();
                let reach = near.radius.max(far.sqrt());
                area = area.min(4.0 * reach * reach);
            }
            let mut shown = working.field.like((area / SHOWN_CELLS).sqrt());
            let under = Under::Other(&working.field);
            // Too short a drag for a gradient as yet: nothing to show.
            let laid = shown.fill(&surface, &filling.recipe, under, &mut filling.reach);
            let slots = shown.slots().to_vec();
            filling.shown = laid.is_ok().then_some(shown);
            slots
        };
        let part = filling.part;
        self.spray.filling = Some(filling);
        json!({ "part": part, "filament": filament, "slots": slots, "unfilled": unfilled })
    }

    /// Let go (`airbrush_fill_release`): what is shown is laid. Why not,
    /// where it cannot be.
    pub(in crate::api::paint) fn fill_end(&mut self) -> Option<&'static str> {
        let filling = self.spray.filling.take()?;
        let unfilled = if filling.passed.is_none() {
            self.fill_with(filling.part, &filling.recipe, filling.reach)
        } else {
            None
        };
        self.drop_unsprayed(filling.part);
        unfilled
    }

    /// "Re-apply last" (`airbrush_apply_recipe`): each part's last gradient
    /// or pattern again.
    pub(in crate::api::paint) fn fill_again(&mut self) -> Option<&'static str> {
        self.spray.filling = None;
        let mut unfilled = None;
        for index in 0..self.parts.len() {
            let recipe = match self.spray.working.get(&index) {
                Some(working) => working.field.recipe(),
                None => self.kept(index).1.and_then(|field| field.recipe()),
            };
            if let Some(recipe) = recipe {
                self.work(index);
                unfilled = self.fill_with(index, &recipe, None).or(unfilled);
                self.drop_unsprayed(index);
            }
        }
        unfilled
    }

    fn fill_with(
        &mut self,
        index: usize,
        recipe: &Recipe,
        mut reach: Option<Reach>,
    ) -> Option<&'static str> {
        let surface = self.surface(index);
        let working = self.work(index);
        match (working.field).fill(&surface, recipe, Under::Held, &mut reach) {
            Ok(changed) => {
                working.touch(changed);
                None
            }
            Err(error) => Some(why(error)),
        }
    }

    /// A field nothing was laid on is not kept beside the model's.
    fn drop_unsprayed(&mut self, index: usize) {
        let bare = |working: &Working| working.blocks.is_empty() && working.stuck.is_none();
        if self.spray.working.get(&index).is_some_and(bare) {
            self.spray.working.remove(&index);
        }
    }

    /// The blocks of what letting go would lay, once each time it changed.
    pub(super) fn shown_blocks(&mut self, body: &mut Vec<u8>) -> usize {
        let Some(filling) = &mut self.spray.filling else {
            return 0;
        };
        let Some(shown) = filling.shown.take() else {
            return 0;
        };
        let mut blocks: BTreeMap<u64, Vec<u64>> = BTreeMap::new();
        for key in shown.keys() {
            blocks.entry(airbrush::block_of(key)).or_default().push(key);
        }
        let part = &self.parts[filling.part];
        for (number, cells) in (0_u32..).zip(blocks.values_mut()) {
            cells.sort_unstable();
            let which = [filling.part as u32 | OVERLAY, number | SHOWN];
            push_squares(body, which, part, &shown, cells.iter().copied());
        }
        blocks.len()
    }
}
