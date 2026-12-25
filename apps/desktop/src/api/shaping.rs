//! "Edit" (Gizmos/GLGizmoEdit.cpp): the face or the chain of edges under
//! the pointer, a face pushed or pulled, and edges cut or rounded
//! (`edge_engine::edited`).
//!
//! The page keeps the pick as it was given it and hands it back with how
//! it is to be grown; what that is now is worked out here each
//! time, so it follows its part through a push, a move or an undo.

use edge_engine::{
    edited::{Along, Bevel, BevelError, Grow, Looks, MOST_SEGMENTS, PushError},
    measure::{Pick, Take},
};
use serde_json::{Value, json};

use super::{
    Session,
    emboss::three,
    i18n::{fill, tr},
    measure::{MOST_SHOWN, anchor_json, anchor_of, number},
    needed,
};

/// The calls answered here.
pub(super) const JSON: [&str; 3] = ["shape_look", "shape_push", "shape_bevel"];

/// The most lines the page is sent to show, each two points.
const MOST_LINES: usize = 50_000;

/// GLGizmoEdit.hpp: how far a push goes, and how wide a chamfer can be
/// asked for (`BevelWidthMin`, `BevelWidthMax`), in mm.
const FARTHEST: f64 = 10_000.0;
const WIDTHS: [f64; 2] = [0.01, 50.0];

fn fail(why: impl std::fmt::Display) -> String {
    why.to_string()
}

fn angle(args: &Value, name: &str) -> Result<f64, String> {
    Ok(number(args, name)?.clamp(0.0, 180.0))
}

/// How a face is grown: `take` "face", all within `within` degrees, or
/// "curved", by `step` and `total` degrees.
fn grow_of(args: &Value) -> Result<Grow, String> {
    match needed(args, "take")? {
        "face" => Ok(Grow::Flat {
            within: angle(args, "within")?,
        }),
        "curved" => Ok(Grow::Curved {
            step: angle(args, "step")?,
            total: angle(args, "total")?,
        }),
        other => Err(format!("there is no face named {other}")),
    }
}

/// How a chain goes on: `bend` and `on`, in degrees.
fn along_of(args: &Value) -> Result<Along, String> {
    Ok(Along {
        bend: angle(args, "bend")?,
        on: angle(args, "on")?,
    })
}

impl Session {
    pub(super) fn shape_json(&self, name: &str, args: &Value) -> Result<Value, String> {
        match name {
            "shape_look" => self.shape_look(args),
            "shape_push" => self.shape_push(args),
            "shape_bevel" => self.shape_bevel(args),
            other => Err(format!("there is no command {other}")),
        }
    }

    /// `shape_look { anchor, take, … }`, or with `origin` and `direction`
    /// in the anchor's place what a line of sight meets: the `anchor` and
    /// what it stands for. `is` is null where there is no such edge, or
    /// where the part has another mesh now.
    fn shape_look(&self, args: &Value) -> Result<Value, String> {
        let stage = self.stage_of(args)?;
        let bed = stage.bed();
        let nothing = json!({ "project": stage.id, "anchor": null, "is": null });
        let anchor = if args.get("anchor").is_some() {
            anchor_of(args, "anchor")?
        } else {
            let (origin, way) = (three(args, "origin")?, three(args, "direction")?);
            let near = |_: f64| 0.0;
            let (what, take) = (Pick::Triangle, Take::Point);
            let hit = stage.file.as_ref().and_then(|file| {
                let surfaces = &self.surfaces;
                (file.model).measure_hit(bed.as_ref(), surfaces, origin, way, &near, what, take)
            });
            match hit {
                Some((anchor, _)) => anchor,
                None => return Ok(nothing),
            }
        };
        let Some(file) = &stage.file else {
            return Ok(nothing);
        };
        let Ok(look) = (file.model).edit_look(bed.as_ref(), &self.looks, &anchor) else {
            return Ok(nothing);
        };
        let shown = |mut lines: Vec<[f64; 3]>| {
            lines.truncate(2 * MOST_LINES);
            lines
        };
        let is = if needed(args, "take")? == "chain" {
            look.chain(along_of(args)?).map(|(chain, far)| {
                json!({
                    "edges": chain.edges.len(),
                    "closed": chain.closed,
                    "far": far,
                    "lines": shown(look.seen.lines(&chain)),
                })
            })
        } else {
            look.face(grow_of(args)?).map(|face| {
                json!({
                    "triangles": face.triangles.len(),
                    "area": face.area,
                    "normal": face.normal,
                    "middle": face.middle,
                    "lines": shown(look.seen.outline(&face)),
                    "fill": (face.triangles.len() <= MOST_SHOWN).then(|| {
                        (face.triangles.iter())
                            .filter_map(|triangle| look.seen.corners(*triangle))
                            .collect::<Vec<_>>()
                    }),
                })
            })
        };
        Ok(json!({ "project": stage.id, "anchor": anchor_json(&anchor), "is": is }))
    }

    /// `shape_push { anchor, take, …, by }`: "Push / pull", one step of the
    /// history.
    fn shape_push(&self, args: &Value) -> Result<Value, String> {
        let stage = self.stage_of(args)?;
        let file = stage.file.as_ref().ok_or("the project has no model")?;
        let anchor = anchor_of(args, "anchor")?;
        let by = number(args, "by")?.clamp(-FARTHEST, FARTHEST);
        let mut model = file.model.clone();
        model
            .edit_push(
                stage.bed().as_ref(),
                &self.looks,
                &anchor,
                grow_of(args)?,
                by,
            )
            .map_err(fail)?
            .map_err(|why| match why {
                PushError::Nothing => tr("Nothing is selected."),
                PushError::Whole => {
                    tr("That selection is the whole part. Use the Move gizmo to move a whole part.")
                }
                PushError::TooFar => {
                    tr("That distance is larger than the part, so it was not applied.")
                }
                PushError::InsideOut => {
                    tr("That push would make the part intersect itself, so it was not applied. Try a smaller distance.")
                }
            })?;
        self.embossed(&stage, model, "Edit", false, Some(anchor.part), None)
    }

    /// `shape_bevel { anchor, bend, on, width, segments }`: "Apply bevel",
    /// one step of the history; one segment is a chamfer.
    fn shape_bevel(&self, args: &Value) -> Result<Value, String> {
        let stage = self.stage_of(args)?;
        let file = stage.file.as_ref().ok_or("the project has no model")?;
        let anchor = anchor_of(args, "anchor")?;
        let width = number(args, "width")?.clamp(WIDTHS[0], WIDTHS[1]);
        let segments = number(args, "segments")?.clamp(1.0, f64::from(MOST_SEGMENTS));
        let how = Bevel {
            width,
            segments: segments as u32,
        };
        let mut model = file.model.clone();
        let made = model
            .edit_bevel(
                stage.bed().as_ref(),
                &self.looks,
                &anchor,
                along_of(args)?,
                &how,
            )
            .map_err(fail)?
            .map_err(|why| match why {
                BevelError::Edges => {
                    tr("That selection contains an edge shared by more than two faces, which cannot be bevelled. Repair the part first.")
                }
                BevelError::Flat => tr("Those edges are too flat to bevel."),
                BevelError::Small => {
                    tr("The width does not fit anywhere on this selection. Try a smaller value.")
                }
                BevelError::Mixed | BevelError::Failed => {
                    tr("The bevel did not produce a valid solid, so nothing was changed. Try a smaller width or fewer segments.")
                }
            })?;
        let name = "Bevel edges";
        let mut answer = self.embossed(&stage, model, name, false, Some(anchor.part), None)?;
        if made < width - 1e-6 {
            answer["note"] = json!(fill(
                &tr(
                    "Width clamped to %1% mm: the faces next to the selection are too small for the value you asked for."
                ),
                &[&format!("{made:.2}")]
            ));
        }
        Ok(answer)
    }
}

/// What the session keeps for it.
pub(super) type Known = Looks;

#[cfg(test)]
mod tests;
