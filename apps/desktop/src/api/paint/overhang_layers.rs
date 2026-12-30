//! "By layer (before slicing)" of "Support Painting": what the supports of
//! an object would hold up and what they would leave, on its faces and layer
//! by layer, while it is painted (GLGizmoFdmSupports.cpp
//! `update_layer_preview`, `set_layer_preview_layer`,
//! `paint_layer_preview_facets`; SupportOverhangHighlight.cpp
//! `support_overhang_preview_exact`).
//!
//! The answer is the engine's own: the one copy is sliced by itself with
//! automatic supports on, whatever its settings say of them, and what
//! hangs over on each layer is brought back onto its faces
//! ([`edge_engine::Sliced::overhang_faces`]). A slice asked for while
//! another is on its way calls that one off.

use std::{
    sync::{Arc, Mutex, atomic::Ordering},
    time::Instant,
};

use edge_config::Value as Setting;
use edge_engine::{
    FacesOf, HELD, LOOSE, LayerRange, Model, ModelObject, OverhangFaces, PaintKind, PartKind,
    Shape, Transform, selector::Affine,
};
use serde_json::{Value, json};

use super::super::{
    AtomicBool, Choices, Progress, Session, Watch, Work, i18n, lock, refused, settings, whole,
};
use super::{overhang_rule, push_triangle, to32};
use settings::items::global;

/// Objects of more faces are not looked through
/// (`LAYER_PREVIEW_MAX_FACETS`).
const MOST_FACES: usize = 3_000_000;
/// How far over a layer's top its areas are drawn, in mm.
const OVER: f64 = 0.02;

/// What a preview is made from (`layer_preview_key`).
#[derive(PartialEq)]
struct Key {
    project: u32,
    copy: u64,
    /// The parts with their paint and settings, compared by where it is
    /// held: an edit makes another.
    shape: Same,
    stands: Transform,
    own: Vec<(String, String)>,
    ranges: Vec<LayerRange>,
    profile: Option<Vec<f64>>,
    choices: Choices,
    /// The two thresholds as set in the tool; none for the settings'.
    thresholds: Option<(f64, f64)>,
}

struct Same(Arc<Shape>);

impl PartialEq for Same {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// A preview, as it was last made.
pub(super) struct Preview {
    key: Key,
    number: u64,
    object: u64,
    /// The plate's coordinates to the object's.
    back: Affine,
    faces: OverhangFaces,
    tree: bool,
    ms: f64,
}

#[derive(Default)]
pub(super) struct Previews {
    made: Mutex<Option<Arc<Preview>>>,
    /// The one on its way.
    work: Mutex<Option<Arc<Work>>>,
    count: std::sync::atomic::AtomicU64,
}

impl Previews {
    pub(super) fn cancel(&self) {
        if let Some(work) = lock(&self.work).take() {
            work.cancel.store(true, Ordering::Relaxed);
        }
    }

    #[cfg(test)]
    pub(super) fn on_its_way(&self, work: Arc<Work>) {
        *lock(&self.work) = Some(work);
    }

    pub(super) fn clear(&self) {
        self.cancel();
        *lock(&self.made) = None;
    }

    /// What hangs over of each triangle of the object's printed parts.
    pub(super) fn triangles(&self, object: u64) -> Option<Vec<Vec<u8>>> {
        (lock(&self.made).as_ref())
            .filter(|preview| preview.object == object)
            .map(|preview| preview.faces.triangles.clone())
    }
}

/// The model with nothing but `copy`, which is to be printed.
fn alone(model: &Model, bed: Option<&edge_engine::Bed>, copy: u64) -> Result<Model, String> {
    let gone: Vec<u64> = (model.objects().iter())
        .flat_map(ModelObject::copies)
        .map(edge_engine::ModelCopy::id)
        .filter(|id| *id != copy)
        .collect();
    let mut alone = model.clone();
    (alone.set_printable(bed, &[copy], true)).map_err(|error| error.to_string())?;
    if !gone.is_empty() {
        alone
            .remove(bed, &gone)
            .map_err(|error| error.to_string())?;
    }
    Ok(alone)
}

/// The kind of support with its overhangs found by itself
/// (`support_overhang_simulate_auto`).
fn automatic(kind: Option<&str>) -> &'static str {
    match kind {
        Some(kind) if kind.starts_with("tree") => "tree(auto)",
        _ => "normal(auto)",
    }
}

/// JSON, padded to four bytes, and what follows it.
fn framed(answer: &Value, body: &[u8]) -> Vec<u8> {
    let text = answer.to_string().into_bytes();
    let mut out = Vec::with_capacity(8 + text.len() + body.len());
    out.extend_from_slice(&(text.len() as u32).to_le_bytes());
    out.extend_from_slice(&text);
    while out.len() % 4 != 0 {
        out.push(b' ');
    }
    out.extend_from_slice(body);
    out
}

impl Session {
    /// `overhang_layers { project, copy, angle, overlap, have }` (bytes): a
    /// `u32` length and that many bytes of JSON (padded to four), then
    /// `count` triangles of the object's faces in its own coordinates, as
    /// `paint_event`'s, marked 1 where supports hold them up and 2 where
    /// nothing does. With `angle` (degrees) and `overlap` (percent) those are
    /// gone by in place of the settings'. The JSON has the preview's
    /// `number`, the `tops` of the layers (mm over the bed), on how many
    /// (`over`) anything hangs over, whether the supports are a `tree`, and
    /// `ms`. `{ "same": true }` alone where the one the page has (`have`) is
    /// still good; `{ "cancelled": true }` when another was asked for
    /// meanwhile or the tool closed; `{ "too_many": faces }`. The support
    /// tool must be open on the object.
    pub(super) fn overhang_layers(&self, args: &Value) -> Result<Vec<u8>, String> {
        let started = Instant::now();
        let stage = self.stage_of(args)?;
        let copy = whole(args, "copy")?;
        let file = (stage.file.as_ref()).ok_or("the project is empty: it has no objects")?;
        let model = &file.model;
        let object = (model.objects().iter())
            .find(|object| object.copies().iter().any(|held| held.id() == copy))
            .ok_or_else(|| format!("there is no copy {copy}"))?;
        {
            let held = lock(&self.paint.painter);
            let open = held.as_ref().is_some_and(|painter| {
                painter.kind == PaintKind::Supports && painter.object == object.id()
            });
            if !open {
                return Err("the support painting tool is not open on this object".into());
            }
        }
        let given = |key: &str| args.get(key).and_then(Value::as_f64);
        let thresholds = (given("angle").zip(given("overlap")))
            .map(|(angle, overlap)| (angle.round(), overlap.round()))
            .map(|(angle, overlap)| (angle.clamp(0.0, 90.0), overlap.clamp(0.0, 100.0)));
        let choices = {
            let state = lock(&self.state);
            state.projects[state.target(args)?].choices.clone()
        };
        let stands = (object.copies().iter())
            .find(|held| held.id() == copy)
            .map(edge_engine::ModelCopy::transform)
            .ok_or_else(|| format!("there is no copy {copy}"))?;
        let key = Key {
            project: stage.id,
            copy,
            shape: Same(object.shape().clone()),
            stands,
            own: object.settings(),
            ranges: object.layer_ranges(),
            profile: object.layer_height_profile(),
            choices,
            thresholds,
        };
        let held = lock(&self.paint.layers.made).clone();
        if let Some(held) = held.filter(|held| held.key == key) {
            // What is on its way is of something that is no more.
            self.paint.layers.cancel();
            if args.get("have").and_then(Value::as_u64) == Some(held.number) {
                return Ok(framed(&json!({ "same": true }), &[]));
            }
            return Ok(shown(&held));
        }
        let faces: usize = (object.shape().parts().iter())
            .filter(|part| part.kind == PartKind::Normal)
            .map(|part| part.mesh.triangles.len())
            .sum();
        if faces > MOST_FACES {
            self.paint.layers.clear();
            return Ok(framed(&json!({ "too_many": faces }), &[]));
        }
        let work = Arc::new(Work {
            progress: Mutex::new(Progress::default()),
            cancel: AtomicBool::new(false),
            memory: super::super::memory::Guard::default(),
        });
        if let Some(before) = lock(&self.paint.layers.work).replace(work.clone()) {
            before.cancel.store(true, Ordering::Relaxed);
        }
        let done = self.overhangs_of(args, file, object, &key, &work);
        // Kept only while it is still the one wanted.
        let mut on_its_way = lock(&self.paint.layers.work);
        if on_its_way
            .as_ref()
            .is_some_and(|held| Arc::ptr_eq(held, &work))
        {
            *on_its_way = None;
        }
        if work.cancel.load(Ordering::Relaxed) {
            return Ok(framed(&json!({ "cancelled": true }), &[]));
        }
        let (faces, back, tree) = done?;
        let preview = Arc::new(Preview {
            key,
            number: 1 + self.paint.layers.count.fetch_add(1, Ordering::Relaxed),
            object: object.id(),
            back,
            faces,
            tree,
            ms: started.elapsed().as_secs_f64() * 1e3,
        });
        *lock(&self.paint.layers.made) = Some(preview.clone());
        drop(on_its_way);
        Ok(shown(&preview))
    }

    /// The object sliced by itself, its overhangs on its faces, the plate's
    /// coordinates to its own, and whether its supports are trees.
    fn overhangs_of(
        &self,
        args: &Value,
        file: &super::File,
        object: &ModelObject,
        key: &Key,
        work: &Work,
    ) -> Result<(OverhangFaces, Affine, bool), String> {
        let stage = self.stage_of(args)?;
        let bed = stage.bed();
        let (copy, id) = (key.copy, object.id());
        let plate = (file.model.plate_of(copy)).map(|at| file.model.plates()[at].id());
        let mut alone = alone(&file.model, bed.as_ref(), copy)?;
        // Automatic supports on, for the object too where it has settings of
        // its own; all others as they are.
        let own = |name: &str| (key.own.iter()).find(|(key, _)| key == name);
        let mut changes: Vec<(String, Option<String>)> = Vec::new();
        let mut set = |name: &str, value: String| changes.push((name.to_owned(), Some(value)));
        if own("enable_support").is_some() {
            set("enable_support", "1".into());
        }
        if let Some((_, kind)) = own("support_type") {
            set("support_type", automatic(Some(kind)).into());
        }
        if let Some((angle, overlap)) = key.thresholds {
            set("support_threshold_angle", angle.to_string());
            set("support_threshold_overlap", format!("{overlap}%"));
        }
        if !changes.is_empty() {
            alone
                .set_object_settings(bed.as_ref(), id, &changes)
                .map_err(|error| error.to_string())?;
        }
        let (all, filaments) = global(self, stage.id)?;
        let reach = overhang_rule::tree_angle(object, &all, filaments, key.thresholds)?;
        let (choices, basis) = self.fitted(stage.id, key.choices.clone(), Some(file))?;
        let mut overrides = settings::overrides(&choices, &basis);
        let kind = automatic(all.text("support_type"));
        for (name, value) in [("enable_support", "1"), ("support_type", kind)] {
            (overrides.settings).insert(name, Setting::One(value.into()));
        }
        let plate = plate.or_else(|| alone.plates().first().map(|plate| plate.id()));
        let sliced = alone
            .place_for(plate, &basis.chosen, &overrides)
            .and_then(|loaded| edge_engine::prepare(loaded, &basis.chosen, &overrides))
            .and_then(|job| edge_engine::slice(job, &Watch(work)))
            .map_err(|error| refused(&error))?;
        let object = (alone.objects().iter())
            .find(|held| held.id() == id)
            .ok_or("the object has nothing to print")?;
        let stands = (object.copies().iter())
            .find(|held| held.id() == copy)
            .map(|held| Affine::from_transform(&held.transform()))
            .ok_or("the object has nothing to print")?;
        let parts: Vec<FacesOf<'_>> = (object.shape().parts().iter())
            .filter(|part| part.kind == PartKind::Normal)
            .map(|part| FacesOf {
                mesh: &part.mesh,
                world: stands.after(&Affine::from_transform(&part.transform)),
            })
            .collect();
        let past = reach.map(|angle| move |height: f64| height / angle.to_radians().tan());
        let faces = sliced
            .overhang_faces(
                0,
                &parts,
                (past.as_ref()).map(|past| past as &(dyn Fn(f64) -> f64 + Sync)),
            )
            .map_err(|error| refused(&error))?;
        let back = stands.inverse().ok_or("the object is flat")?;
        Ok((faces, back, reach.is_some()))
    }

    /// `overhang_layer_cut { number, layer }` (bytes): a `u32` count and that
    /// many triangles, marked as `overhang_layers`' are: what hangs over on
    /// `layer`, from 1, just over its top.
    pub(super) fn overhang_layer_cut(&self, args: &Value) -> Result<Vec<u8>, String> {
        let (number, layer) = (whole(args, "number")?, whole(args, "layer")?);
        let held = lock(&self.paint.layers.made).clone();
        let preview = held
            .filter(|held| held.number == number)
            .ok_or("this preview is no longer held")?;
        let index = usize::try_from(layer)
            .ok()
            .and_then(|layer| layer.checked_sub(1))
            .filter(|index| *index < preview.faces.tops.len())
            .ok_or_else(|| format!("there is no layer {layer}"))?;
        let z = preview.faces.tops[index] + OVER;
        let mut out = vec![0; 4];
        let mut count = 0u32;
        for (on, mark) in [
            (&preview.faces.held[index], HELD),
            (&preview.faces.loose[index], LOOSE),
        ] {
            for corners in on {
                let corners = corners.map(|[x, y]| to32(preview.back.apply64([x, y, z])));
                push_triangle(&mut out, corners, mark);
                count += 1;
            }
        }
        out[..4].copy_from_slice(&count.to_le_bytes());
        Ok(out)
    }
}

/// A preview for the page.
fn shown(preview: &Preview) -> Vec<u8> {
    let faces = &preview.faces;
    let count = faces.held_faces.len() + faces.loose_faces.len();
    let mut body = Vec::with_capacity(48 * count);
    for (on, mark) in [(&faces.held_faces, HELD), (&faces.loose_faces, LOOSE)] {
        for corners in on {
            let corners = corners.map(|corner| to32(preview.back.apply64(corner)));
            push_triangle(&mut body, corners, mark);
        }
    }
    let answer = json!({
        "number": preview.number,
        "count": count,
        "tops": faces.tops,
        "over": faces.layers(),
        "tree": preview.tree,
        "ms": preview.ms,
        "said": said(preview),
    });
    framed(&answer, &body)
}

fn said(preview: &Preview) -> String {
    let (over, all) = (preview.faces.layers(), preview.faces.tops.len());
    let ms = preview.ms.round();
    let form = if preview.tree {
        i18n::tr("%1% of %2% layers overhang. Red is what the placed tree reaches (%3% ms).")
    } else {
        i18n::tr("%1% of %2% layers overhang (%3% ms)")
    };
    i18n::fill(&form, &[&over, &all, &ms])
}
