//! "Sculpt" (Gizmos/GLGizmoSculpt.cpp): a part shaped by brushes
//! (`edge_engine::sculpted`).
//!
//! A stroke is the session's: the page sends the lines of sight under the
//! pointer and is sent the triangles that changed, in the order and the
//! form its mesh has them, to be put over them there. Letting go of the
//! button makes the stroke one step of the history.
//!
//! An answer in bytes is a `u32` length, as many bytes of JSON, blanks to a
//! multiple of 4, and then stretches of triangles: a `u32` for the first, a
//! `u32` for how many, and 48 bytes for each (`paint::push_triangle`). All
//! numbers little-endian.

use edge_engine::{
    measure::{Feature, Pick, Take},
    sculpted::{Guard, Hands, MOST, Ray, Settings, Shown, Tool},
};
use serde_json::{Value, json};

use super::{
    Session,
    emboss::three,
    i18n::{fill, tr},
    measure::number,
    needed,
    paint::push_triangle,
    scene::mark_byte,
};

/// The calls answered here.
pub(super) const JSON: [&str; 5] = [
    "sculpt_look",
    "sculpt_keep",
    "sculpt_clear",
    "sculpt_subdivide",
    "sculpt_close",
];
pub(super) const BYTES: [&str; 4] = ["sculpt_press", "sculpt_draw", "sculpt_back", "sculpt_held"];

/// GLGizmoSculpt.hpp `CursorRadiusMin`, `CursorRadiusMax`, in mm, and
/// `StrengthMin`; "Clay height" and "Edge angle" as `on_render_input_window`
/// limits them.
const RADIUS: [f64; 2] = [0.4, 20.0];
const STRENGTH: [f64; 2] = [0.05, 1.0];
const CLAY: [f64; 2] = [0.01, 0.5];
const ANGLE: [f64; 2] = [10.0, 170.0];

/// The most lines of sight taken from one call.
const MOST_RAYS: usize = 4096;

/// The mark of a triangle no brush moves (`scene.js` `MARKS`); no filament
/// and no kind of part has it.
const MARK_HELD: u8 = 255;

/// What the session keeps for it.
pub(super) type Known = Hands;

fn fail(why: impl std::fmt::Display) -> String {
    why.to_string()
}

fn tool_of(args: &Value) -> Result<Tool, String> {
    Ok(match needed(args, "tool")? {
        "grab" => Tool::Grab,
        "inflate" => Tool::Inflate,
        "deflate" => Tool::Deflate,
        "smooth" => Tool::Smooth,
        "flatten" => Tool::Flatten,
        "crease" => Tool::Crease,
        "pinch" => Tool::Pinch,
        "nudge" => Tool::Nudge,
        "snakehook" => Tool::SnakeHook,
        "claystrips" => Tool::ClayStrips,
        "mask" => Tool::Mask,
        other => return Err(format!("there is no brush named {other}")),
    })
}

fn on(args: &Value, name: &str) -> bool {
    args.get(name).and_then(Value::as_bool) == Some(true)
}

fn guard_of(args: &Value) -> Result<Guard, String> {
    Ok(Guard {
        bed: on(args, "bed"),
        sharp: match args.get("sharp") {
            None | Some(Value::Null) => None,
            Some(_) => Some(number(args, "sharp")?.clamp(ANGLE[0], ANGLE[1])),
        },
    })
}

fn which_of(args: &Value) -> Result<(u64, u64), String> {
    let id = |name: &str| {
        (args.get(name).and_then(Value::as_u64)).ok_or_else(|| format!("{name} was not given"))
    };
    Ok((id("copy")?, id("part")?))
}

/// `rays`: lines of sight, each six numbers, from where and which way.
fn rays_of(args: &Value) -> Result<Vec<Ray>, String> {
    let list = args.get("rays").and_then(Value::as_array);
    (list.ok_or("rays was not given")?.iter().take(MOST_RAYS))
        .map(|ray| {
            let list: Option<Vec<f64>> =
                (ray.as_array()).and_then(|ray| ray.iter().map(Value::as_f64).collect());
            match list.as_deref() {
                Some(&[x, y, z, u, v, w]) => Ok(Ray {
                    from: [x, y, z],
                    way: [u, v, w],
                }),
                _ => Err("a line of sight is six numbers".into()),
            }
        })
        .collect()
}

/// An answer with the triangles that changed. A few that did not between
/// two that did would cost less than another stretch, but are not at hand.
fn changed(answer: &Value, mut shown: Vec<Shown>) -> Vec<u8> {
    shown.sort_by_key(|one| one.triangle);
    let text = answer.to_string().into_bytes();
    let mut out = Vec::with_capacity(8 + text.len() + 56 * shown.len());
    out.extend_from_slice(&(text.len() as u32).to_le_bytes());
    out.extend_from_slice(&text);
    out.resize(out.len().next_multiple_of(4), b' ');
    for run in shown.chunk_by(|a, b| a.triangle + 1 == b.triangle) {
        out.extend_from_slice(&run[0].triangle.to_le_bytes());
        out.extend_from_slice(&(run.len() as u32).to_le_bytes());
        for one in run {
            let mark = if one.held {
                MARK_HELD
            } else {
                mark_byte(one.mark)
            };
            push_triangle(&mut out, one.corners, mark);
        }
    }
    out
}

impl Session {
    pub(super) fn sculpt_json(&self, name: &str, args: &Value) -> Result<Value, String> {
        match name {
            "sculpt_look" => self.sculpt_look(args),
            "sculpt_keep" => self.sculpt_keep(args),
            "sculpt_clear" => self.sculpt_clear(args),
            "sculpt_subdivide" => self.sculpt_subdivide(args),
            "sculpt_close" => {
                self.hands.close();
                Ok(json!({}))
            }
            other => Err(format!("there is no command {other}")),
        }
    }

    pub(super) fn sculpt_bytes(&self, name: &str, args: &Value) -> Result<Vec<u8>, String> {
        match name {
            "sculpt_press" => self.sculpt_press(args),
            "sculpt_draw" => {
                let shown = self.hands.draw(&rays_of(args)?, on(args, "turned"));
                Ok(changed(&json!({ "at": self.hands.at() }), shown))
            }
            "sculpt_back" => Ok(changed(&json!({}), self.hands.take_back())),
            "sculpt_held" => self.sculpt_held(args),
            other => Err(format!("there is no call named {other}")),
        }
    }

    /// `sculpt_look { copy, part, radius, bed, sharp }`: what the panel says
    /// of a part, `is`; with `origin` and `direction` also what a line of
    /// sight meets, `hit`, and its edges are those about that place. `is`
    /// is null without a part, and `hit` where there is none.
    fn sculpt_look(&self, args: &Value) -> Result<Value, String> {
        let stage = self.stage_of(args)?;
        let bed = stage.bed();
        let mut answer = json!({ "project": stage.id, "hit": null, "is": null });
        let Some(file) = &stage.file else {
            return Ok(answer);
        };
        let mut brush = None;
        if args.get("origin").is_some() {
            let (origin, way) = (three(args, "origin")?, three(args, "direction")?);
            let near = |_: f64| 0.0;
            let (what, take) = (Pick::Triangle, Take::Point);
            let surfaces = &self.surfaces;
            let hit =
                (file.model).measure_hit(bed.as_ref(), surfaces, origin, way, &near, what, take);
            if let Some((anchor, Feature::Point(at))) = hit {
                answer["hit"] = json!({ "copy": anchor.copy, "part": anchor.part, "at": at });
                brush = Some(((anchor.copy, anchor.part), at));
            }
        }
        if args.get("part").is_none_or(Value::is_null) {
            return Ok(answer);
        }
        let which = which_of(args)?;
        let radius = number(args, "radius")?.clamp(RADIUS[0], RADIUS[1]);
        let brush = (brush.filter(|(part, _)| *part == which)).map(|(_, at)| (at, radius));
        let guard = guard_of(args)?;
        // Gone since, or not one to sculpt.
        if let Ok(is) = (file.model).sculpt_state(bed.as_ref(), &self.hands, which, guard, brush) {
            answer["is"] = json!({
                "triangles": is.triangles,
                "on_bed": is.on_bed,
                "masked": is.masked,
                "edges": is.edges,
                "most": MOST,
            });
        }
        Ok(answer)
    }

    /// `sculpt_press { copy, part, rays: [one], forward, tool, radius,
    /// strength, soft, keep, clay, bed, sharp, turned }`: a stroke begun.
    /// `pressed` is false beside the part.
    fn sculpt_press(&self, args: &Value) -> Result<Vec<u8>, String> {
        let stage = self.stage_of(args)?;
        let file = stage.file.as_ref().ok_or("the project has no model")?;
        let limited = |name: &str, [low, high]: [f64; 2]| {
            Ok::<_, String>(number(args, name)?.clamp(low, high))
        };
        let how = Settings {
            tool: tool_of(args)?,
            radius: limited("radius", RADIUS)?,
            strength: limited("strength", STRENGTH)?,
            soft: on(args, "soft"),
            keep: on(args, "keep"),
            clay: limited("clay", CLAY)?,
        };
        let ray = *(rays_of(args)?.first()).ok_or("rays was not given")?;
        let shown = (file.model)
            .sculpt_press(
                stage.bed().as_ref(),
                &self.hands,
                which_of(args)?,
                guard_of(args)?,
                how,
                (ray, three(args, "forward")?),
                on(args, "turned"),
            )
            .map_err(fail)?;
        let answer = json!({ "pressed": shown.is_some(), "at": self.hands.at() });
        Ok(changed(&answer, shown.unwrap_or_default()))
    }

    /// `sculpt_held { copy, part, bed, sharp }`: the triangles no brush
    /// moves.
    fn sculpt_held(&self, args: &Value) -> Result<Vec<u8>, String> {
        let stage = self.stage_of(args)?;
        let file = stage.file.as_ref().ok_or("the project has no model")?;
        let (which, guard) = (which_of(args)?, guard_of(args)?);
        let shown = (file.model)
            .sculpt_held(stage.bed().as_ref(), &self.hands, which, guard)
            .map_err(fail)?;
        Ok(changed(&json!({}), shown))
    }

    /// `sculpt_keep {}`: the stroke let go of, one step of the history. A
    /// stroke that moved nothing, one of the mask, answers null.
    fn sculpt_keep(&self, args: &Value) -> Result<Value, String> {
        let stage = self.stage_of(args)?;
        let file = stage.file.as_ref().ok_or("the project has no model")?;
        let mut model = file.model.clone();
        let kept = model
            .sculpt_keep(stage.bed().as_ref(), &self.hands)
            .map_err(fail)?;
        match kept {
            Some(part) => self.embossed(&stage, model, "Sculpt", false, Some(part), None),
            None => Ok(Value::Null),
        }
    }

    /// `sculpt_clear { copy, part, bed, sharp }`: "Clear mask".
    fn sculpt_clear(&self, args: &Value) -> Result<Value, String> {
        let stage = self.stage_of(args)?;
        let file = stage.file.as_ref().ok_or("the project has no model")?;
        let (which, guard) = (which_of(args)?, guard_of(args)?);
        (file.model)
            .sculpt_clear(stage.bed().as_ref(), &self.hands, which, guard)
            .map_err(fail)?;
        Ok(json!({}))
    }

    /// `sculpt_subdivide { copy, part }`: "Subdivide", one step of the
    /// history.
    fn sculpt_subdivide(&self, args: &Value) -> Result<Value, String> {
        let stage = self.stage_of(args)?;
        let file = stage.file.as_ref().ok_or("the project has no model")?;
        let which = which_of(args)?;
        let mut model = file.model.clone();
        let bed = stage.bed();
        if !model.sculpt_subdivide(bed.as_ref(), which).map_err(fail)? {
            return Err(fill(
                &tr("Subdividing would exceed %1% triangles."),
                &[&MOST.to_string()],
            ));
        }
        let name = "Subdivide for sculpting";
        self.embossed(&stage, model, name, false, Some(which.1), None)
    }
}

#[cfg(test)]
mod tests;
