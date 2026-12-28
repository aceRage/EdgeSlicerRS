//! "Auto-paint seam" of "Seam painting": seam enforcers painted where the
//! slicer would put the seam in one of the aligned positions
//! (GLGizmoSeam.cpp `render_auto_paint_section`, `start_auto_paint`,
//! `apply_auto_paint`; Jobs/SeamAutoPaintJob.cpp).
//!
//! The seams are the engine's own plan ([`edge_engine::Sliced::planned_seams`]):
//! of the plate's slice where it is sliced as it stands, else of a slice made
//! here of the object by itself, with what stands against it. The object's
//! own seam settings stay as they are.

use std::sync::{Arc, Mutex, atomic::Ordering};

use edge_engine::{
    Chosen, Model, ModelObject, Overrides, PaintKind, PartKind, Seam, seam_paint,
    selector::{Affine, Selector},
};
use serde_json::{Value, json};

use super::super::{
    AtomicBool, Done, File, Progress, Session, Watch, Work, edit::push_step, i18n, lock, needed,
    refused, settings, slot, whole,
};
use settings::items::{global, laid_over};

/// The positions it takes, in the order of its list; the first where the
/// settings have another.
const MODES: [&str; 5] = ["aligned", "aligned_back", "aligned_front", "left", "right"];
/// The strip's width by hand, in mm.
const STRIP: (f64, f64) = (0.2, 5.0);

/// The place of a copy among its plate's labels, by which the engine knows
/// its objects.
fn label_of(
    model: &Model,
    plate: Option<u32>,
    copy: u64,
    (chosen, overrides): (&Chosen, &Overrides),
) -> Result<Option<usize>, String> {
    let loaded = (model.place_for(plate, chosen, overrides)).map_err(|error| error.to_string())?;
    Ok(loaded.labels.iter().position(|label| {
        (model.objects().get(label.object))
            .and_then(|object| object.copies().get(label.copy))
            .is_some_and(|held| held.id() == copy)
    }))
}

fn object_of(model: &Model, copy: u64) -> Result<&ModelObject, String> {
    (model.objects().iter())
        .find(|object| object.copies().iter().any(|held| held.id() == copy))
        .ok_or_else(|| format!("there is no copy {copy}"))
}

/// The model with the object's copies on the plate and nothing else but,
/// with `neighbours`, what comes within a millimetre of `copy`: the seams go
/// to where objects meet as well (`SeamAutoPaintJob::private_model`).
fn by_itself(
    model: &Model,
    bed: Option<&edge_engine::Bed>,
    plate: Option<u32>,
    copy: u64,
    neighbours: bool,
) -> Result<Model, String> {
    let object = object_of(model, copy)?;
    let on_plate: Vec<u64> = (model.plates().iter())
        .filter(|held| Some(held.id()) == plate)
        .flat_map(|held| held.copies().to_vec())
        .collect();
    let copies = || {
        (model.objects().iter()).flat_map(|object| object.copies().iter().map(move |c| (object, c)))
    };
    let target = copies()
        .find(|(_, held)| held.id() == copy)
        .and_then(|(_, held)| held.reach());
    let near = |reach: Option<[[f64; 3]; 2]>| match (reach, target) {
        (Some(a), Some(b)) => (0..3).all(|i| a[0][i] <= b[1][i] + 1.0 && a[1][i] >= b[0][i] - 1.0),
        _ => false,
    };
    let (kept, gone): (Vec<_>, Vec<_>) = copies().partition(|(of, held)| {
        held.id() == copy
            || (on_plate.contains(&held.id())
                && (of.id() == object.id() || (neighbours && near(held.reach()))))
    });
    let ids = |list: Vec<(&ModelObject, &edge_engine::ModelCopy)>| -> Vec<u64> {
        list.into_iter().map(|(_, held)| held.id()).collect()
    };
    let (kept, gone) = (ids(kept), ids(gone));
    let mut alone = model.clone();
    // The seams are wanted of what is not to be printed too.
    alone
        .set_printable(bed, &kept, true)
        .map_err(|error| error.to_string())?;
    if !gone.is_empty() {
        alone
            .remove(bed, &gone)
            .map_err(|error| error.to_string())?;
    }
    Ok(alone)
}

impl Session {
    pub(super) fn seam_auto_cancel(&self) {
        if let Some(work) = lock(&self.paint.auto).take() {
            work.cancel.store(true, Ordering::Relaxed);
        }
    }

    /// What the section starts at: the object's settings as a slice would
    /// have them (`load_auto_paint_defaults`).
    pub(super) fn seam_auto_start(
        &self,
        project: u32,
        object: &ModelObject,
    ) -> Result<Value, String> {
        let (global, _) = global(self, project)?;
        let settings = laid_over(&global, &object.settings());
        let position = settings.text("seam_position").unwrap_or_default();
        let nozzle = (settings.floats("nozzle_diameter").ok().flatten())
            .and_then(|nozzles| nozzles.into_iter().flatten().next())
            .unwrap_or(0.4);
        let width = ["outer_wall_line_width", "line_width"]
            .into_iter()
            .filter_map(|key| settings.float_or_percent(key).ok().flatten())
            .map(|width| width.resolve(nozzle))
            .find(|width| *width > 0.0)
            .unwrap_or(edge_extrusion::Flow::auto_width(nozzle));
        Ok(json!({
            "mode": MODES.iter().find(|mode| **mode == position).unwrap_or(&MODES[0]),
            "part_joints": settings.flag("seam_prefer_part_joints").ok().flatten().unwrap_or(true),
            "line_width": width,
        }))
    }

    /// Paints the seams of an object: `seam_auto { project, copy, mode,
    /// part_joints, width, replace }`. `mode` is one of [`MODES`]; `width`
    /// the strip's, in mm, or null for two of each wall's lines; with
    /// `replace` what is painted goes first, and does not count for where
    /// the seams go. Answers when it is done, with what any edit does and
    /// `said`, or `{ "cancelled": true }`. A tool of the seam's must be open
    /// on the object; closing it calls this off.
    pub(super) fn seam_auto(&self, args: &Value) -> Result<Value, String> {
        let work = Arc::new(Work {
            progress: Mutex::new(Progress::default()),
            cancel: AtomicBool::new(false),
            memory: super::super::memory::Guard::default(),
        });
        {
            let mut auto = lock(&self.paint.auto);
            if auto.is_some() {
                return Err("the seams are being painted already".into());
            }
            *auto = Some(work.clone());
        }
        let done = self.seam_auto_by(args, &work);
        let mut auto = lock(&self.paint.auto);
        if auto.as_ref().is_some_and(|held| Arc::ptr_eq(held, &work)) {
            *auto = None;
        }
        drop(auto);
        if work.cancel.load(Ordering::Relaxed) {
            return Ok(json!({ "cancelled": true }));
        }
        done
    }

    fn seam_auto_by(&self, args: &Value, work: &Work) -> Result<Value, String> {
        let stage = self.stage_of(args)?;
        let copy = whole(args, "copy")?;
        let mode = needed(args, "mode")?;
        let setup = (MODES.contains(&mode).then(|| Seam::named(mode)).flatten())
            .ok_or_else(|| format!("mode cannot be {mode}"))?;
        let flag = |key: &str| args.get(key).and_then(Value::as_bool).unwrap_or(true);
        let (part_joints, replace) = (flag("part_joints"), flag("replace"));
        let strip = (args.get("width").and_then(Value::as_f64))
            .map(|width| width.clamp(STRIP.0, STRIP.1) as f32);
        let file = (stage.file.as_ref()).ok_or("the project is empty: it has no objects")?;
        let model = &file.model;
        let object = object_of(model, copy)?;
        {
            let held = lock(&self.paint.painter);
            let open = held.as_ref().is_some_and(|painter| {
                painter.kind == PaintKind::Seam && painter.object == object.id()
            });
            if !open {
                return Err("the seam painting tool is not open on this object".into());
            }
        }
        let failed =
            |error: String| i18n::fill(&i18n::tr("Auto-paint seam failed: %1%"), &[&error]);
        let plate = (model.plate_of(copy)).map(|at| model.plates()[at].id());
        let sliced = self.sliced_as_it_stands(stage.id, file, plate, copy);
        let from_plate = sliced.is_some();
        let nothing = || failed(i18n::tr("The object has nothing to print."));
        let planned = |sliced: &edge_engine::Sliced, at: usize| {
            sliced
                .planned_seams(at, setup, part_joints, !replace)
                .map_err(|error| failed(refused(&error)))
        };
        let (layers, transform) = match sliced {
            Some((done, at)) => (
                planned(&done.sliced, at)?,
                (object.copies().iter())
                    .find(|held| held.id() == copy)
                    .map(edge_engine::ModelCopy::transform),
            ),
            None => {
                let bed = stage.bed();
                if plate.is_none() && !model.plates().is_empty() {
                    return Err(nothing());
                }
                let alone = by_itself(model, bed.as_ref(), plate, copy, part_joints)?;
                let choices = {
                    let state = lock(&self.state);
                    state.projects[state.target(args)?].choices.clone()
                };
                let (choices, basis) = self.fitted(stage.id, choices, Some(file))?;
                let overrides = settings::overrides(&choices, &basis);
                let plate = plate.or_else(|| alone.plates().first().map(|plate| plate.id()));
                let at = label_of(&alone, plate, copy, (&basis.chosen, &overrides))?
                    .ok_or_else(nothing)?;
                let sliced = alone
                    .place_for(plate, &basis.chosen, &overrides)
                    .and_then(|loaded| edge_engine::prepare(loaded, &basis.chosen, &overrides))
                    .and_then(|job| edge_engine::slice(job, &Watch(work)))
                    .map_err(|error| failed(refused(&error)))?;
                (
                    planned(&sliced, at)?,
                    (object_of(&alone, copy)?.copies().iter())
                        .find(|held| held.id() == copy)
                        .map(edge_engine::ModelCopy::transform),
                )
            }
        };
        if work.cancel.load(Ordering::Relaxed) {
            return Ok(Value::Null);
        }
        let stands = Affine::from_transform(&transform.ok_or_else(nothing)?);
        let shape = object.shape();
        let mut parts: Vec<_> = (shape.parts().iter().zip(shape.part_ids()))
            .filter(|(part, _)| part.kind == PartKind::Normal)
            .map(|(part, id)| {
                let (topology, tree) = self.paint_tools(&part.mesh);
                let mut selector = Selector::new(&part.mesh, topology);
                if !replace {
                    let codes = part.paint_codes(PaintKind::Seam);
                    selector.load_all(codes.iter().map(|(at, code)| (*at, code.as_str())), 2);
                }
                let world = stands.after(&Affine::from_transform(&part.transform));
                (*id, tree, world, selector)
            })
            .collect();
        let seams = {
            let mut on: Vec<seam_paint::Part<'_>> = (parts.iter_mut())
                .map(|(_, tree, world, selector)| seam_paint::Part {
                    tree,
                    world: *world,
                    selector,
                })
                .collect();
            seam_paint::paint(&layers, &mut on, strip)
        };
        if seams == 0 {
            // Nothing is erased for it either.
            return Ok(json!({
                "seams": 0,
                "said": i18n::tr("Auto-paint seam found no outer wall to paint a seam on."),
            }));
        }
        let codes: Vec<(u64, Vec<(u32, String)>)> = (parts.iter())
            .map(|(id, _, _, selector)| (*id, selector.serialize()))
            .collect();
        let mut next = model.clone();
        let changed = next
            .set_paint(stage.bed().as_ref(), object.id(), PaintKind::Seam, &codes)
            .map_err(|error| error.to_string())?;
        if changed {
            let next = Arc::new(File::of(next));
            let mut state = lock(&self.state);
            let still = state.index_of(stage.id).filter(|at| {
                (state.projects[*at].file.as_ref()).is_some_and(|now| Arc::ptr_eq(now, file))
            });
            let Some(at) = still else {
                return Err(i18n::tr(
                    "Auto-paint seam was discarded: the seam painting tool was closed or the object changed.",
                ));
            };
            if work.cancel.load(Ordering::Relaxed) {
                return Ok(Value::Null);
            }
            let project = &mut state.projects[at];
            let before = project.file.replace(next);
            push_step(project, "Auto-paint seam", before, None);
        }
        let source = if from_plate {
            i18n::tr("from the sliced plate")
        } else {
            i18n::tr("from a background slice of the walls")
        };
        let said = i18n::fill(
            &i18n::tr("Auto-paint seam painted %1% seams (%2%)."),
            &[&seams, &source],
        );
        self.edited(
            stage.id,
            json!({ "done": "Auto-paint seam", "seams": seams, "said": said, "from_plate": from_plate }),
        )
    }

    /// The slice of a copy's plate, where it is of the project as it stands,
    /// and the copy's place in it. An edit or a setting changed takes a
    /// slice away, so that one kept is good.
    fn sliced_as_it_stands(
        &self,
        project: u32,
        file: &Arc<File>,
        plate: Option<u32>,
        copy: u64,
    ) -> Option<(Arc<Done>, usize)> {
        if file.model.bare() {
            return None;
        }
        let (done, choices) = {
            let state = lock(&self.state);
            let project = &state.projects[state.index_of(project)?];
            let same = (project.file.as_ref()).is_some_and(|now| Arc::ptr_eq(now, file));
            // A calibration's slice is not the object's as it is set.
            if !same || project.calibration.is_some() {
                return None;
            }
            let done = project.results.get(&slot(plate))?.clone();
            (done, project.choices.clone())
        };
        let (choices, basis) = self.fitted(project, choices, Some(file)).ok()?;
        let overrides = settings::overrides(&choices, &basis);
        let at = label_of(&file.model, plate, copy, (&basis.chosen, &overrides)).ok()??;
        Some((done, at))
    }
}
