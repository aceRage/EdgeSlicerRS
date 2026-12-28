//! "Bake fins..." and "Bake stabilizers..." of an object's menu: what stands
//! beside the object made geometry of the model (GUI_ObjectList.cpp
//! `bake_fins`, `bake_stabilizers`; FinBakeDialog.cpp,
//! StabilizerBakeDialog.cpp; Jobs/FinBakeJob.cpp, StabilizerBakeJob.cpp).
//! The work is the engine's ([`edge_engine::Model::bake`]).
//!
//! The reference bakes the plate's last slice, and its window shows that from
//! above. Here the object is sliced for it, so that the plate needs no slice;
//! what was made is seen in the scene, where one undo takes it back.

use std::sync::{Arc, Mutex, atomic::Ordering};

use edge_engine::{Bake, BakedInto, Baking, ModelObject};
use serde_json::{Value, json};

use super::edit::push_step;
use super::i18n::{fill, tr};
use super::settings::{self, items};
use super::{AtomicBool, File, Progress, Session, Watch, Work, lock, needed, refused, whole};

/// The calls answered here.
pub(super) const JSON: [&str; 3] = ["bake_start", "bake", "bake_cancel"];

/// A part of this name is brim fins baked before (`has_baked_brim_fins`).
const BRIM_PART: &str = "Brim fins";

fn asked_of(args: &Value) -> Result<Baking, String> {
    match needed(args, "what")? {
        "fins" => Ok(Baking::Fins),
        "stabilizers" => Ok(Baking::Stabilizers),
        other => Err(format!("what cannot be {other}")),
    }
}

fn object_of(file: &File, id: u64) -> Result<&ModelObject, String> {
    (file.model.objects().iter())
        .find(|object| object.id() == id)
        .ok_or_else(|| format!("there is no object {id}"))
}

/// What the object is called, in what is said of it.
fn name_of(object: &ModelObject) -> String {
    match object.name() {
        "" => "object".to_owned(),
        name => name.to_owned(),
    }
}

/// A length with two places, as the reference says it.
fn mm(length: f64) -> String {
    format!("{length:.2}")
}

/// What was made, in the reference's words.
fn said(made: &BakedInto, how: Bake, name: &str, ears_off: bool, gaps: [f64; 2]) -> String {
    let beside = &made.beside;
    let [sliced, least] = gaps;
    let wider = !how.apart && sliced < least - 1e-4;
    let mut all: Vec<String> = Vec::new();
    if how.what == Baking::Stabilizers {
        let found = beside.stabilizers.clone().unwrap_or_default();
        all.push(match found.ribs {
            true => fill(
                &tr("Baked %1% stabilizer ribs with %2% tines of \"%3%\" into %4% triangles."),
                &[&found.ribs_standing, &found.tines, &name, &made.triangles],
            ),
            false => fill(
                &tr("Baked %1% stabilizer struts of \"%2%\" into %3% triangles."),
                &[&found.struts, &name, &made.triangles],
            ),
        });
        if how.apart {
            if found.ribs && found.tines > 0 {
                all.push(tr(
                    "As a separate object the rib tines only touch the part; bake as a part of the object for tines that fuse.",
                ));
            }
            all.push(fill(
&tr("They are the object \"%1%\": it does not follow moves of the part or arrange, so bake again after moving the part."),
                &[&made.name],
            ));
        }
        all.push(tr("The object's live side stabilizers are now off."));
        if !found.ribs && wider {
            all.push(fill(
                &tr("The tips keep a %1% mm gap from the part (the slice used %2% mm)."),
                &[&mm(least), &mm(sliced)],
            ));
        }
        if !found.unreachable.is_empty() {
            all.push(fill(
                &tr("%1% painted stabilizer point(s) could not be reached."),
                &[&found.unreachable.len()],
            ));
        }
        return all.join(" ");
    }
    let (fins, walls, brim) = (&beside.fins, &beside.walls, &beside.brim_fins);
    let fin_count = fins.as_ref().map_or(0, |fins| fins.standing);
    let fin_tines = fins.as_ref().map_or(0, |fins| fins.tines);
    let brim_alone = fins.is_none() && walls.is_none();
    all.push(match (brim, walls) {
        (Some(brim), _) if brim_alone => fill(
            &tr("Baked %1% brim fins with %2% web beads of \"%3%\" into %4% triangles."),
            &[&brim.standing, &brim.webs, &name, &made.triangles],
        ),
        (_, Some(walls)) => fill(
            &tr("Baked %1% fins and %2% fin walls with %3% tines of \"%4%\" into %5% triangles."),
            &[
                &fin_count,
                &walls.standing,
                &(fin_tines + walls.tines),
                &name,
                &made.triangles,
            ],
        ),
        _ => fill(
            &tr("Baked %1% fins with %2% tines of \"%3%\" into %4% triangles."),
            &[&fin_count, &fin_tines, &name, &made.triangles],
        ),
    });
    all.push(match (how.apart, brim_alone) {
        (true, _) => fill(
&tr("They are the object \"%1%\": its tines only catch the part, and it does not follow moves of the part or arrange, so bake again after moving the part."),
            &[&made.name],
        ),
        (false, true) => tr(
            "They are a part of the object, so their webs fuse into it, and they are saved and exported with it.",
        ),
        (false, false) => {
            tr("They are a part of the object, so their tines fuse into it.")
        }
    });
    if let Some(brim) = brim.as_ref().filter(|_| !brim_alone) {
        all.push(fill(
            &tr("Its %1% brim fins are in them too."),
            &[&brim.standing],
        ));
    }
    all.push(match (brim, walls) {
        (Some(_), _) if brim_alone => tr("The object's live brim fins are now off."),
        (Some(_), _) => tr("The object's live fins, fin walls and brim fins are now off."),
        (None, Some(_)) => tr("The object's live fins and fin walls are now off."),
        (None, None) => tr("The object's live fins are now off."),
    });
    if ears_off {
        all.push(tr(
            "Its brim ears are off, so no ears are placed round the baked fins.",
        ));
    }
    if let Some(lost) = brim.as_ref().map(|brim| brim.lost).filter(|lost| *lost > 0) {
        all.push(fill(
            &tr("%1% brim fin(s) were left out (support blockers, or no room beside the part)."),
            &[&lost],
        ));
    }
    if wider && !brim_alone {
        all.push(fill(
            &tr("The fin walls keep a %1% mm gap from the part (the slice used %2% mm)."),
            &[&mm(least), &mm(sliced)],
        ));
    }
    let lost = fins.as_ref().map_or(0, |fins| fins.unreachable.len());
    if lost > 0 {
        let text = tr("%1% painted fin spot(s) could not be reached.");
        all.push(fill(&text, &[&lost]));
    }
    let lost = walls.as_ref().map_or(0, |walls| walls.unreachable.len());
    if lost > 0 {
        let text = tr("%1% fin spot(s) painted on a downward face could not be reached by a wall.");
        all.push(fill(&text, &[&lost]));
    }
    all.join(" ")
}

impl Session {
    pub(super) fn bake_json(&self, call: &str, args: &Value) -> Result<Value, String> {
        match call {
            "bake_start" => self.bake_start(args),
            "bake" => self.bake(args),
            "bake_cancel" => {
                if let Some(work) = lock(&self.baking).take() {
                    work.cancel.store(true, Ordering::Relaxed);
                }
                Ok(json!({}))
            }
            other => Err(format!("there is no call named {other}")),
        }
    }

    /// What the window goes by: `bake_start { project, object, what }`, where
    /// `what` is "fins" or "stabilizers". Refused where the object has none.
    fn bake_start(&self, args: &Value) -> Result<Value, String> {
        let stage = self.stage_of(args)?;
        let what = asked_of(args)?;
        let file = (stage.file.as_ref()).ok_or("the project is empty: it has no objects")?;
        let object = object_of(file, whole(args, "object")?)?;
        let (global, _) = items::global(self, stage.id)?;
        let settings = items::laid_over(&global, &object.settings());
        let text = |key: &str| settings.text(key).unwrap_or_default().to_owned();
        let on = |key: &str| !matches!(settings.text(key), None | Some("off" | "0"));
        let number = |key: &str| settings.float(key).ok().flatten().unwrap_or(0.0);
        let [fins, walls, brim] = ["support_fins", "support_fin_walls", "brim_fins"].map(on);
        let mut mode: Vec<String> = Vec::new();
        match what {
            Baking::Stabilizers => {
                if !on("stabilizer_supports") {
                    return Err(tr(
                        "Turn on the object's side stabilizers (Auto or Manual) before baking them.",
                    ));
                }
                mode.push(match text("stabilizer_supports").as_str() {
                    "auto" => tr("Auto"),
                    _ => tr("Manual"),
                });
            }
            Baking::Fins => {
                if !(fins || walls || brim) {
                    return Err(tr(
                        "Turn on the object's support fins, fin walls or brim fins before baking them.",
                    ));
                }
                if fins {
                    mode.push(match text("support_fins").as_str() {
                        "painted" => tr("Painted"),
                        _ => tr("Auto"),
                    });
                }
                if walls {
                    mode.push(match text("support_fin_walls").as_str() {
                        "full" => tr("walls Full"),
                        _ => tr("walls Auto"),
                    });
                }
                if brim {
                    mode.push(tr("brim fins"));
                }
            }
        }
        let ears = matches!(text("brim_type").as_str(), "brim_ears" | "painted");
        Ok(json!({
            "object": object.id(),
            "name": name_of(object),
            "mode": mode.join(", "),
            "fins": fins,
            "walls": walls,
            "brim": brim,
            "gap": number("support_fin_gap"),
            "brim_gap": number("brim_fin_gap"),
            "web_gap": number("brim_fin_web_gap"),
            "ears": brim && ears,
            "brim_part": brim && (object.shape().parts().iter())
                .any(|part| part.name.as_deref() == Some(BRIM_PART)),
            "ribs": text("stabilizer_column_shape") == "rib",
            "tip": number("stabilizer_tip_diameter"),
            "tip_gap": number("stabilizer_tip_gap"),
            "rib_gap": number("stabilizer_tip_gap").max(edge_engine::RIB_GAP),
            "layer_height": number("layer_height"),
            "support_filament": settings.integer("support_filament").ok().flatten().unwrap_or(0) > 0,
            "by_object": text("print_sequence") == "by object",
            // One part is every copy's.
            "as_part": file.model.bakes_into(object.id()),
            "least_gap": edge_engine::BAKED_GAP,
            "web_into": edge_engine::BAKED_WEB_INTO,
            "wide": edge_engine::BAKED_WIDE,
        }))
    }

    /// Bakes: `bake { project, object, what, apart, wide, ears_off }`.
    /// `apart` makes an object of its own, else a part of the object; `wide`
    /// tines that any slicer prints, else of one line; `ears_off` turns the
    /// object's brim ears off. Answers when it is done, with what any edit
    /// does and `said`, or `{ "cancelled": true }` after `bake_cancel`.
    fn bake(&self, args: &Value) -> Result<Value, String> {
        let work = Arc::new(Work {
            progress: Mutex::new(Progress::default()),
            cancel: AtomicBool::new(false),
            memory: super::memory::Guard::default(),
        });
        {
            let mut baking = lock(&self.baking);
            if baking.is_some() {
                return Err("something is being baked already".into());
            }
            *baking = Some(work.clone());
        }
        let done = self.bake_by(args, &work);
        let mut baking = lock(&self.baking);
        if baking.as_ref().is_some_and(|held| Arc::ptr_eq(held, &work)) {
            *baking = None;
        }
        drop(baking);
        if work.cancel.load(Ordering::Relaxed) {
            return Ok(json!({ "cancelled": true }));
        }
        done
    }

    fn bake_by(&self, args: &Value, work: &Work) -> Result<Value, String> {
        let stage = self.stage_of(args)?;
        let flag = |key: &str| args.get(key).and_then(Value::as_bool).unwrap_or(false);
        let how = Bake {
            what: asked_of(args)?,
            apart: flag("apart"),
            wide: args.get("wide").and_then(Value::as_bool).unwrap_or(true),
        };
        let about = self.bake_start(args)?;
        let file = (stage.file.as_ref()).ok_or("the project is empty: it has no objects")?;
        let object = object_of(file, whole(args, "object")?)?;
        let name = name_of(object);
        let ears_off = flag("ears_off") && about["ears"] == json!(true);
        let (step, failed, gone, gap) = match how.what {
            Baking::Fins => (
                "Bake fins",
                tr("Could not bake the fins of \"%1%\": %2%."),
                tr("\"%1%\" was removed while its fins were being baked; nothing was changed."),
                "gap",
            ),
            Baking::Stabilizers => (
                "Bake stabilizers",
                tr("Could not bake the stabilizers of \"%1%\": %2%."),
                tr(
                    "\"%1%\" was removed while its stabilizers were being baked; nothing was changed.",
                ),
                "tip_gap",
            ),
        };
        let choices = {
            let state = lock(&self.state);
            state.projects[state.target(args)?].choices.clone()
        };
        let (choices, basis) = self.fitted(stage.id, choices, Some(file))?;
        let overrides = settings::overrides(&choices, &basis);
        let mut next = file.model.clone();
        let made = next
            .bake(
                object.id(),
                how,
                ears_off,
                (&basis.chosen, &overrides),
                &Watch(work),
            )
            .map_err(|error| fill(&failed, &[&name, &refused(&error)]))?;
        {
            let next = Arc::new(File::of(next));
            let mut state = lock(&self.state);
            // An edit made meanwhile is not to be lost, nor is this to be
            // put over it.
            let still = state.index_of(stage.id).filter(|at| {
                (state.projects[*at].file.as_ref()).is_some_and(|now| Arc::ptr_eq(now, file))
            });
            let Some(at) = still else {
                return Err(fill(&gone, &[&name]));
            };
            if work.cancel.load(Ordering::Relaxed) {
                return Ok(Value::Null);
            }
            let project = &mut state.projects[at];
            let before = project.file.replace(next);
            push_step(project, step, before, None);
        }
        let gaps = [about[gap].as_f64().unwrap_or(0.0), edge_engine::BAKED_GAP];
        self.edited(
            stage.id,
            json!({
                "done": step,
                "said": said(&made, how, &name, ears_off, gaps),
                "part": made.part,
                "copies": made.copies,
            }),
        )
    }
}

#[cfg(test)]
mod tests;
