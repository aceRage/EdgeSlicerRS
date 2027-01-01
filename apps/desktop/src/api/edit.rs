//! Edits to what stands on a project's plates, and taking them back.
//!
//! A project's model is held as it stands (`File`); an edit makes the next
//! one from a copy of it, which is cheap because the meshes are shared,
//! and the one before goes onto the project's undo history, as the
//! reference takes a snapshot before each change (Utils/UndoRedo.cpp,
//! `Plater::take_snapshot`). Taking an edit back puts that model in place
//! again. Either way the slices of the plates that would now slice
//! otherwise are let go, and a slice that is running is called off, as the
//! reference invalidates a plate's result when what is on it changes
//! (PartPlate.cpp `update_slice_result_valid_state`).
//!
//! The page asks for all of it with one call, `scene_edit`, which names
//! what to do (`op`), and with `undo` and `redo`. Each answers the project
//! and its scene as they then are, so the page asks for nothing more.

use std::{
    path::Path,
    sync::{Arc, atomic::Ordering},
};

use edge_engine::{
    Applied, Bed, BedEdge, LAST_LAYER, LayerSequence, Model, Opened, PartKind, PlateSettings,
    PreciseSeam, SourceUnit, Transform,
};
use serde_json::{Value, json};

use super::{
    File, Project, Session,
    filaments::FilamentChoices,
    lock, needed, reloading,
    scene::{Stage, kind_of},
    settings::{color_pattern, items, plate_vase, support_groups},
    text, whole,
};

mod align;
pub(super) mod ears;
mod fill_bed;
mod fit_volume;
pub(super) mod primitives;

/// The calls answered here.
pub(super) const JSON: [&str; 23] = [
    "scale_to_volume",
    "plate_vase_asks",
    "split_asks",
    "scene_edit",
    "reload_files",
    "fill_bed",
    "undo",
    "redo",
    "scene_faces",
    "scene_face_at",
    "scene_surface_at",
    "cut_section",
    "cut_pick",
    "cut_parts",
    "cut_recipe",
    "cut_pin",
    "cut_flexi",
    "cut_tac",
    "cut_preview",
    "cut_snap",
    "cut_draw",
    "cut_draw_hits",
    "cut_place",
];

/// The calls here answered in bytes (`Session::call_bytes`).
pub(super) const BYTES: [&str; 3] = ["cut_parts_mesh", "cut_connector_mesh", "cut_preview_mesh"];

/// The most edits a project keeps to take back. The reference keeps as
/// many as fit in a tenth of the machine's memory (UndoRedo.cpp
/// `StackImpl`); a step here is a list of where things stand, so a count
/// serves.
const DEPTH: usize = 200;

/// What is said of a plate that cannot be sliced for an object reaching
/// over its edge: the reference's own words (Plater.cpp
/// `validate_current_plate`).
pub(super) const OVER_THE_EDGE: &str = "An object is laid over the boundary of plate or exceeds the height limit.\nPlease solve the problem by moving it totally on or off the plate, and confirming that the height is within the build volume.";

/// Whether something that is to be printed on a plate reaches over the
/// plate's edge, the `edge` of a bed that is no box, or over the `height` its printer prints to.
pub(super) fn over_the_edge(
    file: &File,
    bed: Option<&Bed>,
    edge: Option<&BedEdge>,
    height: Option<f64>,
    plate: Option<u32>,
) -> bool {
    let Some(plate) = plate else { return false };
    let model = &file.model;
    let on = model
        .plates()
        .iter()
        .find(|held| held.id() == plate)
        .map(|held| held.copies())
        .unwrap_or_default();
    model
        .objects()
        .iter()
        .flat_map(|object| object.copies())
        .filter(|copy| copy.printable() && on.contains(&copy.id()))
        .filter(|copy| !model.stands_off(bed, copy.id()))
        .any(|copy| {
            model.overhangs(bed, copy.id())
                || edge.is_some_and(|edge| model.over_the_curve(bed, edge, copy.id()))
                || model.rises_over(height, copy.id())
        })
}

/// One step of the history: what was done, and the model on its far side;
/// for an edit of the filament list, the presets and what was set over
/// them on its far side too (`filaments`).
struct Step {
    name: String,
    file: Option<Arc<File>>,
    filaments: Option<FilamentChoices>,
    /// For a step that chose a nozzle's process, what was chosen on its
    /// far side.
    processes: Option<super::nozzles::Processes>,
    /// For a step that took the nozzles from the printer, what the project
    /// was sliced with on its far side.
    synced: Option<Box<super::nozzles::Synced>>,
    /// For a step that gave the printer another number of extruders, what
    /// was set over it on its far side.
    counted: Option<super::settings::extruder_count::Counted>,
    /// For a step that gave the project other settings of its own, all it
    /// was sliced with on its far side.
    choices: Option<Box<super::Choices>>,
    /// How far the prime towers are turned, for a step that turned them.
    turned: Option<super::plate_towers::Turned>,
    /// The page's tool as it was on this side of the step, when the page
    /// said (`tool_state` of the edit, of undo and redo): the reference's
    /// snapshot keeps the open gizmo and its state with the model
    /// (GLGizmosManager.hpp `save`, `load`; GLGizmoMeshBoolean.cpp
    /// `on_save`, `on_load`), and taking the step back or making it again
    /// opens it as it was. `None` when the page did not say; `Some(null)`
    /// for no tool.
    tool: Option<Value>,
    /// The tool on the other side of the step, once known: kept for when
    /// the step comes back, as the reference's snapshots stay where they
    /// are while undo and redo move between them.
    other_tool: Option<Value>,
}

/// Puts an edit made to a project on its undo history, `before` being the
/// model it was made to (and, for one of the filament list, the choices
/// it was made to), and lets go of what it made stale.
pub(super) fn push_step(
    project: &mut Project,
    name: &str,
    before: Option<Arc<File>>,
    filaments: Option<FilamentChoices>,
) {
    let history = &mut project.history;
    history.undo.push(Step {
        name: name.to_owned(),
        file: before.clone(),
        filaments,
        processes: None,
        synced: None,
        counted: None,
        choices: None,
        turned: None,
        tool: None,
        other_tool: None,
    });
    if history.undo.len() > DEPTH {
        history.undo.remove(0);
    }
    history.redo.clear();
    history.revision += 1;
    settle(project, before.as_deref());
}

/// Puts a choice of the nozzles' processes on a project's undo history,
/// `before` being what was chosen until now.
pub(super) fn push_nozzle_step(
    project: &mut Project,
    name: &str,
    before: super::nozzles::Processes,
) {
    push_step(project, name, project.file.clone(), None);
    if let Some(step) = project.history.undo.last_mut() {
        step.processes = Some(before);
    }
}

/// Puts settings taken into a project on its undo history: `file` and
/// `before` what it held and was sliced with until now.
pub(super) fn push_settings(
    project: &mut Project,
    name: &str,
    file: Option<Arc<File>>,
    before: super::Choices,
) {
    push_step(project, name, file, None);
    if let Some(step) = project.history.undo.last_mut() {
        step.choices = Some(Box::new(before));
    }
    project.forget();
}

/// Puts nozzles taken from the printer on a project's undo history.
pub(super) fn push_synced(
    project: &mut Project,
    name: &str,
    file: Option<Arc<File>>,
    before: super::nozzles::Synced,
) {
    push_step(project, name, file, None);
    if let Some(step) = project.history.undo.last_mut() {
        step.synced = Some(Box::new(before));
    }
}

/// The edits made to a project's model, to take back, and those taken
/// back, to make again.
#[derive(Default)]
pub(super) struct History {
    undo: Vec<Step>,
    redo: Vec<Step>,
    /// Counts every change to the model, so the page can tell one state
    /// from the next.
    revision: u64,
}

impl History {
    /// Takes the last step back off when it is `name` and nothing came
    /// after it, giving what it was made to: the step to come is then
    /// one with it.
    pub(super) fn amend(&mut self, name: &str, before: &mut Option<Arc<File>>) -> bool {
        if self.redo.is_empty() && self.undo.last().is_some_and(|step| step.name == name) {
            let step = self.undo.pop().expect("a last step");
            *before = step.file;
            true
        } else {
            false
        }
    }

    /// Gives the last step the name of the change of the number of
    /// extruders it was part of, and what that changed over the printer.
    pub(super) fn name_last(
        &mut self,
        name: &str,
        counted: super::settings::extruder_count::Counted,
    ) {
        if let Some(step) = self.undo.last_mut() {
            step.name = name.to_owned();
            step.counted = Some(counted);
        }
    }

    /// How many changes the model has seen.
    pub(super) fn revision(&self) -> u64 {
        self.revision
    }

    /// What the page shows of it: whether there is something to take back
    /// or to make again, and what.
    pub(super) fn marks(&self) -> Value {
        json!({
            "revision": self.revision,
            "undo": self.undo.last().map(|step| &step.name),
            "redo": self.redo.last().map(|step| &step.name),
        })
    }
}

/// Stands a project's model, and what its history holds of it, on the bed
/// of the printer it now has, each copy about the middle of its plate where
/// it stood on the one it was laid out for. It is no step of the history, as
/// choosing the printer is none: taking a step back brings back the layout,
/// on the bed there is.
pub(super) fn follow_bed(project: &mut Project, bed: [f64; 4]) {
    let Some(was) = project.bed.replace(bed).filter(|was| *was != bed) else {
        return;
    };
    let (from, to) = (Bed::of(was), Bed::of(bed));
    let mut moved: Vec<(Arc<File>, Arc<File>)> = Vec::new();
    let mut follow = |held: &mut Option<Arc<File>>| {
        let Some(file) = held else { return false };
        if let Some((_, now)) = moved.iter().find(|(was, _)| Arc::ptr_eq(was, file)) {
            *file = now.clone();
            return true;
        }
        let mut model = file.model.clone();
        if !model.move_to_bed(&from, &to) {
            return false;
        }
        let now = Arc::new(File {
            path: file.path.clone(),
            ..File::of(model)
        });
        moved.push((std::mem::replace(file, now.clone()), now));
        true
    };
    let changed = follow(&mut project.file);
    follow(&mut project.opened);
    for step in (project.history.undo.iter_mut()).chain(&mut project.history.redo) {
        follow(&mut step.file);
    }
    if changed {
        project.history.revision += 1;
        project.footprints.clear();
        project.forget();
    }
}

/// Lets go of what a change to a project's model has made stale: the
/// slices and failures of the plates that would now slice otherwise, a
/// slice that is running, the views from above, and a plate shown that is
/// no longer there.
fn settle(project: &mut Project, before: Option<&File>) {
    // The model's settings (its filaments) are in every plate's slice.
    let settings_of = |file: Option<&File>| file.and_then(|file| file.model.settings().cloned());
    // Where the prime towers stand is each plate's own, and in its stamp.
    let but_towers = |settings: &edge_config::Settings| {
        let mut kept = settings.clone();
        for key in edge_engine::TOWER_PLACE {
            kept.remove(key);
        }
        kept
    };
    if !match (settings_of(before), settings_of(project.file.as_deref())) {
        (Some(was), Some(now)) => Arc::ptr_eq(&was, &now) || but_towers(&was) == but_towers(&now),
        (None, None) => true,
        _ => false,
    } {
        project.forget();
    }
    let after = project.file.as_deref();
    // A plate's slot, and what its slice depends on, in a model.
    let stamps = |file: Option<&File>| -> Vec<(u32, edge_engine::PlateStamp)> {
        let Some(file) = file else { return Vec::new() };
        match file.plates.as_slice() {
            [] => vec![(0, file.model.stamp(None))],
            plates => plates
                .iter()
                .map(|plate| (plate.id, file.model.stamp(Some(plate.id))))
                .collect(),
        }
    };
    let (was, now) = (stamps(before), stamps(after));
    let same = |slot: &u32| {
        let of = |stamps: &[(u32, edge_engine::PlateStamp)]| {
            stamps
                .iter()
                .find(|(held, _)| held == slot)
                .map(|(_, stamp)| stamp.clone())
        };
        matches!((of(&was), of(&now)), (Some(a), Some(b)) if a == b)
    };
    if was != now {
        project.changed += 1;
    }
    project.results.retain(|slot, _| same(slot));
    project.failures.retain(|slot, _| same(slot));
    if was != now
        && let Some(work) = &project.work
    {
        work.cancel.store(true, Ordering::Relaxed);
    }
    project.footprints.clear();
    // The plate shown: the one it was on while the model still has it,
    // else the first; none for a model without plates.
    let ids: Vec<u32> = after
        .map(|file| file.plates.iter().map(|plate| plate.id).collect())
        .unwrap_or_default();
    if !project.plate.is_some_and(|plate| ids.contains(&plate)) {
        project.plate = ids.first().copied();
    }
}

/// Takes away each plate's own bed type that `allowed` does not take, as
/// one step of the history, and answers whether there was one (Plater.cpp
/// `normalize_bed_types`, which runs when another printer is chosen).
pub(super) fn reset_bed_types(project: &mut Project, allowed: impl Fn(&str) -> bool) -> bool {
    let Some(file) = project.file.clone() else {
        return false;
    };
    let mut model = file.model.clone();
    if !model.reset_bed_types(allowed) {
        return false;
    }
    let before = project.file.replace(Arc::new(File::of(model)));
    push_step(project, "Plate bed types reset", before, None);
    true
}

/// A matrix as the page has it (sixteen numbers, column by column) as
/// the transform it stands for.
pub(super) fn transform_of(value: &Value) -> Result<Transform, String> {
    let numbers: Vec<f64> = value
        .as_array()
        .map(|list| list.iter().filter_map(Value::as_f64).collect())
        .unwrap_or_default();
    if numbers.len() != 16 || value.as_array().is_some_and(|list| list.len() != 16) {
        return Err("matrix is not sixteen numbers".into());
    }
    Ok(Transform {
        rows: std::array::from_fn(|row| std::array::from_fn(|axis| numbers[row * 4 + axis])),
    })
}

/// The copies or objects a call names, by number.
pub(super) fn ids(args: &Value, key: &str) -> Result<Vec<u64>, String> {
    args.get(key)
        .and_then(Value::as_array)
        .and_then(|list| list.iter().map(Value::as_u64).collect::<Option<Vec<u64>>>())
        .filter(|list| !list.is_empty())
        .ok_or_else(|| format!("{key} was not given"))
}

/// Three numbers a call gives under `key`.
fn numbers(args: &Value, key: &str) -> Result<[f64; 3], String> {
    let list: Vec<f64> = args
        .get(key)
        .and_then(Value::as_array)
        .map(|list| list.iter().filter_map(Value::as_f64).collect())
        .unwrap_or_default();
    <[f64; 3]>::try_from(list).map_err(|_| format!("{key} is not three numbers"))
}

/// What "Cut" is to keep and how ("After cut", the thickness), as a call
/// gives it: each left out is as the tool starts (both kept, laid as they
/// stood, no thickness).
fn cut_options(args: &Value) -> Result<edge_engine::CutOptions, String> {
    let flag = |key: &str, default: bool| -> Result<bool, String> {
        match args.get(key) {
            None | Some(Value::Null) => Ok(default),
            Some(value) => value
                .as_bool()
                .ok_or_else(|| format!("{key} is not true or false")),
        }
    };
    let thickness = match args.get("thickness") {
        None | Some(Value::Null) => 0.0,
        Some(value) => value.as_f64().ok_or("thickness is not a number")?,
    };
    let thickness_from = match text(args, "thickness_from") {
        None | Some("centred") => edge_engine::CutThickness::Centred,
        Some("above") => edge_engine::CutThickness::Above,
        Some("below") => edge_engine::CutThickness::Below,
        Some(other) => return Err(format!("thickness_from cannot be {other}")),
    };
    Ok(edge_engine::CutOptions {
        keep_upper: flag("keep_upper", true)?,
        keep_lower: flag("keep_lower", true)?,
        place_on_cut_upper: flag("place_on_cut_upper", false)?,
        place_on_cut_lower: flag("place_on_cut_lower", false)?,
        flip_upper: flag("flip_upper", false)?,
        flip_lower: flag("flip_lower", false)?,
        to_parts: flag("to_parts", false)?,
        thickness,
        thickness_from,
        groove: match args.get("groove") {
            None | Some(Value::Null) => None,
            Some(groove) => {
                let number = |key: &str| -> Result<f64, String> {
                    groove
                        .get(key)
                        .and_then(Value::as_f64)
                        .filter(|value| value.is_finite())
                        .ok_or_else(|| format!("the groove's {key} was not given"))
                };
                Some(edge_engine::Groove {
                    depth: number("depth")?,
                    width: number("width")?,
                    flaps_angle: number("flaps_angle")?,
                    angle: number("angle")?,
                    depth_tolerance: number("depth_tolerance")?,
                    width_tolerance: number("width_tolerance")?,
                    count: number("count")?.clamp(1.0, 20.0) as usize,
                    gap: number("gap")?,
                    plane_radius: number("plane_radius")?,
                })
            }
        },
        groove_init: match args.get("groove").and_then(|groove| groove.get("init")) {
            None | Some(Value::Null) => None,
            Some(init) => {
                let list: Vec<f64> = init
                    .as_array()
                    .map(|list| list.iter().filter_map(Value::as_f64).collect())
                    .unwrap_or_default();
                Some(
                    <[f64; 4]>::try_from(list.as_slice())
                        .map_err(|_| "the groove's init is not four numbers")?,
                )
            }
        },
        editable: flag("editable", true)?,
        connectors: match args.get("connectors") {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::Array(list)) => list
                .iter()
                .map(connector_of)
                .collect::<Result<Vec<_>, String>>()?,
            Some(_) => return Err("connectors is not a list".into()),
        },
        sheet: match args.get("sheet") {
            None | Some(Value::Null) => None,
            Some(sheet) => Some(sheet_of(sheet)?),
        },
        drawn: match args.get("drawn") {
            None | Some(Value::Null) => None,
            Some(drawn) => Some(drawn_of(drawn)?),
        },
        nozzle: args
            .get("nozzle")
            .and_then(Value::as_f64)
            .filter(|value| *value > 0.0)
            .unwrap_or(0.4),
        snap: match args.get("snap") {
            None | Some(Value::Null) => [0.3, 0.15],
            Some(snap) => {
                let number = |key: &str, least: f64, most: f64| -> Result<f64, String> {
                    snap.get(key)
                        .and_then(Value::as_f64)
                        .filter(|value| (least..=most).contains(value))
                        .ok_or_else(|| format!("the snap's {key} is not from {least} to {most}"))
                };
                [number("space", 0.1, 0.5)?, number("bulge", 0.05, 1.0)?]
            }
        },
        sides: match args.get("sides") {
            None | Some(Value::Null) => None,
            Some(Value::Array(list)) => Some(
                list.iter()
                    .map(|side| side.as_bool().ok_or("sides are true or false"))
                    .collect::<Result<Vec<bool>, _>>()?,
            ),
            Some(_) => return Err("sides is not a list".into()),
        },
    })
}

/// A connector as the page gives it: `at` (on the plane, in the scene),
/// `radius`, `height`, `radius_tolerance`, `height_tolerance` (mm),
/// `z_angle` (radians), `type` (`plug`, `dowel`, `snap`), `style`
/// (`prism`, `frustum`), `shape` (`triangle`, `square`, `hexagon`,
/// `circle`).
fn connector_of(value: &Value) -> Result<edge_engine::Connector, String> {
    use edge_engine::{ConnectorKind, ConnectorShape, ConnectorStyle};
    let number = |key: &str| -> Result<f64, String> {
        value
            .get(key)
            .and_then(Value::as_f64)
            .filter(|value| value.is_finite())
            .ok_or_else(|| format!("a connector's {key} was not given"))
    };
    let at = numbers(value, "at")?;
    let (radius, height) = (number("radius")?, number("height")?);
    if radius <= 0.0 || height <= 0.0 {
        return Err("a connector's radius and height are more than 0".into());
    }
    let word = |key: &str| value.get(key).and_then(Value::as_str).unwrap_or("");
    Ok(edge_engine::Connector {
        at,
        radius,
        height,
        radius_tolerance: number("radius_tolerance")?.max(0.0),
        height_tolerance: number("height_tolerance")?.max(0.0),
        z_angle: number("z_angle")?,
        pin: match value.get("pin") {
            None | Some(Value::Null) => edge_engine::pushfit::Pin::default(),
            Some(pin) => pin_of(pin),
        },
        flexi: match value.get("flexi") {
            None | Some(Value::Null) => edge_engine::flexi::FlexiParams::default(),
            Some(flexi) => flexi_of(flexi),
        },
        tac: match value.get("tac") {
            None | Some(Value::Null) => edge_engine::tac::TacParams::default(),
            Some(tac) => tac_of(tac),
        },
        kind: match word("type") {
            "plug" => ConnectorKind::Plug,
            "dowel" => ConnectorKind::Dowel,
            "snap" => ConnectorKind::Snap,
            "pin" => ConnectorKind::Pin,
            "flexi" => ConnectorKind::Flexi,
            "tac" => ConnectorKind::Tac,
            other => return Err(format!("a connector cannot be a {other}")),
        },
        style: match word("style") {
            "prism" => ConnectorStyle::Prism,
            "frustum" => ConnectorStyle::Frustum,
            other => return Err(format!("a connector's style cannot be {other}")),
        },
        shape: match word("shape") {
            "triangle" => ConnectorShape::Triangle,
            "square" => ConnectorShape::Square,
            "hexagon" => ConnectorShape::Hexagon,
            "circle" => ConnectorShape::Circle,
            other => return Err(format!("a connector's shape cannot be {other}")),
        },
    })
}

/// A pin's shape as the page gives it: the reference's names without
/// their `pushfit_` (`diameter`, `length_upper`, …, `cutout` 0–3, `pose`
/// 0 or 1, the flags true or false), each left out at its default.
pub(super) fn pin_of(value: &Value) -> edge_engine::pushfit::Pin {
    edge_engine::pushfit::Pin::from_attributes(|name| {
        let key = name.strip_prefix("pushfit_").unwrap_or(name);
        match value.get(key)? {
            Value::Bool(flag) => Some(if *flag { 1.0 } else { 0.0 }),
            other => other.as_f64(),
        }
    })
}

/// A pin for the panel (GLGizmoCut.cpp `render_pushfit_inputs`): `pin`
/// as given, or a preset's (`preset` 0 S, 1 M, 2 L, or `auto`: the
/// largest the section takes, its inscribed radius `inscribed`); why it
/// cannot be made, what may go wrong, how it prints, and its outline for
/// the drawing of it.
fn cut_pin(args: &Value) -> Value {
    let mut pin = pin_of(args.get("pin").unwrap_or(&Value::Null));
    let nozzle = args.get("nozzle").and_then(Value::as_f64).unwrap_or(0.4);
    let mut fits = true;
    match args.get("preset") {
        Some(Value::String(word)) if word == "auto" => {
            let inscribed = args.get("inscribed").and_then(Value::as_f64).unwrap_or(0.0);
            (pin, fits) = pin.auto_size(inscribed, 0.0, 0.0);
        }
        Some(preset) if preset.as_u64().is_some_and(|preset| preset < 3) => {
            pin = pin.with_preset(preset.as_u64().unwrap_or(1) as u32);
        }
        _ => {}
    }
    let profile: Vec<[f64; 2]> = pin.profile(0.0, 0.0);
    json!({
        "pin": pin_json(&pin),
        "fits": fits,
        "invalid": pin.invalid(nozzle),
        "warnings": pin.warnings(nozzle, 0.0, 0.0),
        "lies": pin.lies(),
        "why": pin.can_lie().err(),
        "profile": profile,
    })
}

/// A Flexi joint's shape as the page gives it: the reference's names
/// without their `flexi_` (`kind` 0-5, `outer_radius`, …, the flags true or
/// false), each left out at its default.
pub(super) fn flexi_of(value: &Value) -> edge_engine::flexi::FlexiParams {
    edge_engine::flexi::from_attributes(|name| {
        let key = name.strip_prefix("flexi_").unwrap_or(name);
        match value.get(key)? {
            Value::Bool(flag) => Some(if *flag { 1.0 } else { 0.0 }),
            other => other.as_f64(),
        }
    })
}

/// A Flexi joint as the page takes it: [`flexi_of`]'s names.
pub(super) fn flexi_json(p: &edge_engine::flexi::FlexiParams) -> Value {
    let mut out = serde_json::Map::new();
    for (name, value) in edge_engine::flexi::attributes(p) {
        let key = name.trim_start_matches("flexi_").to_owned();
        let flag = matches!(
            key.as_str(),
            "hinge_fold_upper" | "thread_lid_upper" | "thread_left_hand"
        );
        out.insert(
            key,
            if flag {
                json!(value != 0.0)
            } else {
                json!(value)
            },
        );
    }
    Value::Object(out)
}

/// A TAC Joint's settings as the page gives them: the reference's names
/// without their `tac_joint_` (`scale`, `clearance`, `end_clearance`,
/// `offset`, `version`, `attachment` 0-2).
pub(super) fn tac_of(value: &Value) -> edge_engine::tac::TacParams {
    edge_engine::tac::TacParams::from_attributes(|name| {
        value
            .get(name.strip_prefix("tac_joint_").unwrap_or(name))?
            .as_f64()
    })
}

/// A TAC Joint as the page takes it: [`tac_of`]'s names.
pub(super) fn tac_json(p: &edge_engine::tac::TacParams) -> Value {
    let mut out = serde_json::Map::new();
    for (name, value) in p.attributes() {
        out.insert(
            name.trim_start_matches("tac_joint_").to_owned(),
            json!(value),
        );
    }
    Value::Object(out)
}

/// A Flexi joint for the panel (GLGizmoCut.cpp `render_flexi_joint_inputs`,
/// `sync_flexi_params`): `flexi` as given, its clearance held to the
/// nozzle's floor and its gap to the clearance, sized from the section's
/// inscribed radius (`inscribed`) when `auto`; why it cannot be made, how
/// far it reaches across the cut and out of it, and the panel's warnings
/// (the hinge's or the twist lock's axis, `normal` the cut's in the scene,
/// and the slice's gap closing radius `closing`).
fn cut_flexi(args: &Value) -> Value {
    use edge_engine::flexi::{self, FlexiKind};
    let mut p = flexi_of(args.get("flexi").unwrap_or(&Value::Null));
    let nozzle = args.get("nozzle").and_then(Value::as_f64).unwrap_or(0.4);
    let floor = flexi::clearance_floor(nozzle);
    if p.clearance < floor {
        p.clearance = floor;
    }
    if p.gap <= 0.0 {
        p.gap = flexi::default_gap(p.kind);
    }
    if p.gap < p.clearance {
        p.gap = p.clearance;
    }
    if args.get("auto").and_then(Value::as_bool).unwrap_or(false) {
        let inscribed = args.get("inscribed").and_then(Value::as_f64).unwrap_or(0.0);
        p = flexi::auto_size(p, inscribed);
    }
    let normal = numbers(args, "normal").unwrap_or([0.0, 0.0, 1.0]);
    let axes: Vec<[f64; 3]> = ["x", "y"]
        .iter()
        .map(|key| numbers(args, key).unwrap_or([1.0, 0.0, 0.0]))
        .collect();
    let mut warnings: Vec<String> = Vec::new();
    if p.kind == FlexiKind::Hinge {
        let a = p.rotation.to_radians();
        let axis: [f64; 3] = std::array::from_fn(|i| axes[0][i] * a.cos() + axes[1][i] * a.sin());
        if flexi::hinge_axis_needs_care(axis) {
            warnings.push(super::i18n::tr("This hinge's pin axis is not horizontal. A vertical or steeply tilted pin axis needs support inside the bore; rotate the part, or change Rotation so the axis lies flat, or expect to support the bore by hand."));
        }
    }
    if p.kind.is_twist() && flexi::twist_axis_needs_care(normal) {
        warnings.push(super::i18n::tr(if p.kind == FlexiKind::Thread {
            "This cut's axis is not vertical. A thread printed on its side has every turn's upper flank hanging in the air, which sags into the clearance and jams the lid; rotate the part so the cut normal points up, or expect a poor fit."
        } else {
            "This cut's axis is not vertical. A bayonet printed on its side has its lugs and slots overhanging; rotate the part so the cut normal points up for the best fit."
        }));
    }
    let closing = args.get("closing").and_then(Value::as_f64).unwrap_or(0.049);
    if flexi::gap_closing_conflict(&p, closing) {
        let text = super::i18n::tr(
            "Slice gap closing radius (%1% mm) will fuse this clearance shut. Keep it below %2% mm, or raise the clearance.",
        );
        let most = flexi::max_safe_gap_closing_radius(&p);
        warnings.push(
            (text.replace("%1%", &format!("{closing:.3}"))).replace("%2%", &format!("{most:.3}")),
        );
    }
    json!({
        "flexi": flexi_json(&p),
        "floor": floor,
        "invalid": flexi::validate(&p),
        "warnings": warnings,
        "radius": flexi::outer_extent(&p),
        "height": flexi::protrusion_height(&p),
        "hinge_knuckles": flexi::hinge_knuckle_count(&p),
        "thread_starts": flexi::thread_start_count(&p),
        "bayonet_lugs": flexi::bayonet_lug_count(&p),
        // Its outline across the cut, padded by the clearance, its edges
        // sampled (`is_outside_of_cut_contour`, Flexi).
        "outline": sampled(&flexi::footprint_corners(&p, 0.0)),
    })
}

/// A TAC Joint for the panel (`render_tac_joint_inputs`): `tac` as given,
/// checked with the cut's faces at `faces`; its size and how far it goes
/// into each half.
fn cut_tac(args: &Value) -> Value {
    let p = tac_of(args.get("tac").unwrap_or(&Value::Null));
    let faces: Vec<f64> = args
        .get("faces")
        .and_then(Value::as_array)
        .map(|list| list.iter().filter_map(Value::as_f64).collect())
        .unwrap_or_default();
    let (lo, hi) = (
        faces.first().copied().unwrap_or(0.0),
        faces.get(1).copied().unwrap_or(0.0),
    );
    let scale = f64::from(p.scale);
    let half = 5.5 * scale;
    json!({
        "tac": tac_json(&p),
        "invalid": edge_engine::tac::validate(&p, lo, hi),
        "size": [4.09 * scale, 3.34 * scale, 11.0 * scale],
        "insertion": [half + f64::from(p.offset) - hi, half - f64::from(p.offset) + lo],
        "radius": edge_engine::tac::footprint_radius(&p),
        // The socket's outline across the cut: its corners and its faces'
        // middles (`is_outside_of_cut_contour`, TAC Joint).
        "outline": edge_engine::tac::cutter_mesh(&p).map_or_else(Vec::new, |mesh| {
            let mut out: Vec<[f64; 2]> = mesh
                .vertices
                .iter()
                .map(|v| [f64::from(v[0]), f64::from(v[1])])
                .collect();
            for at in 0..mesh.triangles.len() {
                let [a, b, c] = mesh.triangle(at);
                out.push([
                    f64::from(a[0] + b[0] + c[0]) / 3.0,
                    f64::from(a[1] + b[1] + c[1]) / 3.0,
                ]);
            }
            out
        }),
    })
}

/// A closed outline with each edge sampled eight times.
fn sampled(corners: &[[f64; 2]]) -> Vec<[f64; 2]> {
    let n = corners.len();
    let mut out = Vec::with_capacity(8 * n);
    for (at, a) in corners.iter().enumerate() {
        let b = corners[(at + 1) % n];
        for k in 0..8 {
            let t = f64::from(k) / 8.0;
            out.push([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]);
        }
    }
    out
}

/// A pin as the page takes it: [`pin_of`]'s names.
pub(super) fn pin_json(pin: &edge_engine::pushfit::Pin) -> Value {
    let mut out = serde_json::Map::new();
    for (name, value) in pin.attributes() {
        let key = name.trim_start_matches("pushfit_").to_owned();
        let flag = matches!(
            key.as_str(),
            "lip" | "flat_both_sides" | "hole_groove" | "pointed_end"
        );
        out.insert(
            key,
            if flag {
                json!(value != 0.0)
            } else {
                json!(value)
            },
        );
    }
    Value::Object(out)
}

/// "Cut"'s curved previews ([`Session::cut_preview`]).
#[derive(Default)]
pub(super) struct Previews {
    /// The copy's parts made ready: for the model (its file, by where it is
    /// in memory) and the copy they were made for.
    prepared: Option<(usize, u64, Arc<edge_engine::Prepared>)>,
    /// The preview under way.
    running: Option<edge_engine::BooleanCancel>,
    /// How many have been asked for, and the last made.
    asked: u64,
    last: Option<(u64, [edge_engine::Mesh; 2])>,
    /// The copy's printed parts in the plane's frame, for drawing on.
    in_plane: Option<Arc<draw::InPlane>>,
    /// The surface connectors were last placed on, and what it is of.
    standing: Option<(String, Arc<edge_engine::CutStanding>)>,
}

/// A curved surface as the page gives it: `nx`, `ny` (2–15),
/// `half_u`, `half_v`, `z` (the heights, row by row).
fn sheet_of(value: &Value) -> Result<edge_engine::curved::Sheet, String> {
    let whole = |key: &str| value.get(key).and_then(Value::as_u64).map(|v| v as usize);
    let number = |key: &str| value.get(key).and_then(Value::as_f64);
    let sheet = edge_engine::curved::Sheet {
        nx: whole("nx").ok_or("the surface's nx was not given")?,
        ny: whole("ny").ok_or("the surface's ny was not given")?,
        half_u: number("half_u").ok_or("the surface's half_u was not given")?,
        half_v: number("half_v").ok_or("the surface's half_v was not given")?,
        z: value
            .get("z")
            .and_then(Value::as_array)
            .map(|list| list.iter().filter_map(Value::as_f64).collect())
            .unwrap_or_default(),
    };
    if !sheet.sound() {
        return Err("that is no surface to cut by".into());
    }
    Ok(sheet)
}

/// A drawn cut as the page gives it, in the plane's frame (DrawCut.cpp,
/// `DrawCutRecipe`): `samples` (each `[x, y, z, nx, ny, nz, facet]`),
/// `closed`, `smoothing` (0–1), `strokes` (each stroke's `[first, end)` in
/// `samples`), `finished_open`, `direction` (0 surface normal, 1 view,
/// 2–4 x, y, z), `view`, `extension`, `angle`, `extension_angle` (none:
/// as `angle`), `through_all`, `depth`.
fn drawn_of(value: &Value) -> Result<edge_engine::DrawnCut, String> {
    use edge_engine::drawn::{DrawCutDirection, DrawCutParams, DrawCutSample, RecipeStroke};
    let number = |key: &str| {
        value
            .get(key)
            .and_then(Value::as_f64)
            .filter(|value| value.is_finite())
    };
    let flag = |key: &str| value.get(key).and_then(Value::as_bool).unwrap_or(false);
    let samples = value
        .get("samples")
        .and_then(Value::as_array)
        .ok_or("the drawn cut has no line")?
        .iter()
        .map(|sample| {
            let list: Vec<f64> = sample
                .as_array()
                .map(|list| list.iter().filter_map(Value::as_f64).collect())
                .unwrap_or_default();
            if list.len() != 7 || list.iter().any(|value| !value.is_finite()) {
                return Err("a drawn cut's point is not seven numbers".to_string());
            }
            Ok(DrawCutSample {
                pos: [list[0], list[1], list[2]],
                normal: [list[3], list[4], list[5]],
                facet: list[6].max(0.0) as usize,
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    let strokes = match value.get("strokes") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(list)) => list
            .iter()
            .map(|pair| {
                let pair: Vec<u64> = pair
                    .as_array()
                    .map(|pair| pair.iter().filter_map(Value::as_u64).collect())
                    .unwrap_or_default();
                match pair.as_slice() {
                    [first, end] if first <= end && *end as usize <= samples.len() => {
                        Ok((*first as u32, *end as u32))
                    }
                    _ => Err("a drawn cut's stroke is not two places in its line"),
                }
            })
            .collect::<Result<Vec<_>, _>>()?,
        Some(_) => return Err("strokes is not a list".into()),
    };
    let defaults = DrawCutParams::default();
    let view = numbers(value, "view").unwrap_or(defaults.view_dir);
    let cut = edge_engine::DrawnCut {
        stroke: RecipeStroke {
            samples,
            closed: flag("closed"),
            smoothing: number("smoothing").unwrap_or(0.0).clamp(0.0, 1.0),
            stroke_bounds: strokes,
            finished_open: flag("finished_open"),
        },
        params: DrawCutParams {
            direction: DrawCutDirection::from_index(
                value.get("direction").and_then(Value::as_i64).unwrap_or(0) as i32,
            ),
            view_dir: view,
            extension: number("extension").unwrap_or(defaults.extension).max(0.0),
            angle_deg: number("angle").unwrap_or(0.0).clamp(-90.0, 90.0),
            extension_angle_deg: number("extension_angle").map(|angle| angle.clamp(-90.0, 90.0)),
            through_all: value
                .get("through_all")
                .and_then(Value::as_bool)
                .unwrap_or(defaults.through_all),
            depth: number("depth").unwrap_or(defaults.depth).max(0.0),
            ..defaults
        },
    };
    Ok(cut)
}

/// A drawn cut for the page: [`drawn_of`]'s names.
fn drawn_json(drawn: &edge_engine::RecipeDrawn) -> Value {
    json!({
        "samples": drawn.samples.iter().map(|(pos, normal, facet)| {
            json!([pos[0], pos[1], pos[2], normal[0], normal[1], normal[2], facet])
        }).collect::<Vec<_>>(),
        "closed": drawn.closed,
        "smoothing": drawn.smoothing,
        "strokes": drawn.strokes.iter().map(|(first, end)| json!([first, end])).collect::<Vec<_>>(),
        "finished_open": drawn.finished_open,
        "direction": drawn.direction,
        "view": drawn.view,
        "extension": drawn.extension,
        "angle": drawn.angle,
        "extension_angle": drawn.extension_angle,
        "through_all": drawn.through_all,
        "depth": drawn.depth,
    })
}

/// What an edit by the gizmos or the number fields may be called in the
/// history: the reference's own names for them.
const TRANSFORMS: [&str; 11] = [
    "Move Object",
    "Tool Move",
    "Tool Rotate",
    "Gizmo-Move",
    "Gizmo-Rotate",
    "Gizmo-Scale",
    "Gizmo-Place on Face",
    "Set Position",
    "Set Orientation",
    "Set Scale",
    SNAPPED,
];

/// A face put against another one: a copy left hanging there stays.
const SNAPPED: &str = "Snap to surface";

/// What an edit came to, beyond the model as it then is.
#[derive(Default)]
pub(super) struct Outcome {
    /// What the history calls it.
    pub name: String,
    /// The copies it made, for the page to select.
    pub made: Vec<u64>,
    /// The plate to show afterwards, when the edit says.
    show: Option<u32>,
    /// Something to tell the person.
    pub note: Option<String>,
    /// The part it made, for the page to select.
    part: Option<u64>,
    /// The parts it pasted, for the page to select.
    pub parts: Vec<u64>,
    /// Nothing changed (a plate given the name it had): no step is taken.
    unchanged: bool,
    /// The cut put back to be made again ("Edit cut...").
    recipe: Option<Value>,
    /// How far the prime towers are to be turned.
    turned: Option<super::plate_towers::Turned>,
}

impl Outcome {
    /// Of a step the history calls so.
    pub fn named(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            ..Self::default()
        }
    }

    /// What there is to say of the copies made that their plate had no room
    /// for, which stand beside the plates.
    pub fn beside(&self, model: &Model) -> Option<String> {
        let aside = (self.made.iter())
            .filter(|copy| model.plate_of(**copy).is_none())
            .count();
        (aside > 0).then(|| {
            if aside == 1 {
                "One of the objects added did not fit on the plate and stands beside the plates."
                    .to_owned()
            } else {
                format!(
                    "{aside} of the objects added did not fit on the plate and stand beside the plates."
                )
            }
        })
    }
}

/// The most copies the window "Clone" makes at once (CloneDialog.cpp).
const MOST_CLONES: usize = 1000;

/// What taking something away is called: "Cut Selected Objects" when it was
/// copied first (Plater.cpp `cut_selection_to_clipboard`).
fn removed(args: &Value, name: &str) -> String {
    const CUT: &str = "Cut Selected Objects";
    let cut = text(args, "name") == Some(CUT);
    if cut { CUT } else { name }.to_owned()
}

/// Arranges with the options beside the Arrange button and the settings the
/// project is sliced with; answers what there is to say of it.
fn arranged(
    model: &mut Model,
    bed: Option<&Bed>,
    global: Option<&edge_config::Settings>,
    options: Option<&edge_engine::ArrangeOptions>,
    scope: edge_engine::ArrangeScope<'_>,
) -> Result<Option<String>, String> {
    use super::i18n::{fill, tr};
    let options = options.cloned().unwrap_or_default();
    let arranged = model
        .arrange_with(bed, global, &options, scope)
        .map_err(|error| tr(&error.to_string()))?;
    let mut notes: Vec<String> = (arranged.zero_size.iter())
        .map(|name| {
            fill(
                &tr("Object %s has zero size and can't be arranged."),
                &[name],
            )
        })
        .collect();
    if !arranged.unplaced.is_empty() {
        notes.push(tr(
            "Arranging is done but there are unpacked items. Reduce spacing and try again.",
        ));
    }
    Ok((!notes.is_empty()).then(|| notes.join("\n")))
}

/// "Mesh Boolean": `source` and `tool` (part numbers) of `object` made one
/// by `operation` ("union", "difference", "intersection"), the tool
/// deleted when `delete_input` (always for a union). Answers the part
/// made. A failure changes nothing and is said in the reference's words
/// (GLGizmoMeshBoolean.cpp `warning_text`), with why where the reference
/// has words for it. A boolean that leaves nothing is said in the words of
/// the reference's `empty_text` (since aceRage/EdgeSlicer#1005). Also answers whether the tool was to go
/// and stayed, being the object's last printed part.
fn mesh_boolean(model: &mut Model, bed: Option<&Bed>, args: &Value) -> Result<(u64, bool), String> {
    use super::i18n::{fill, tr};
    use edge_engine::{BooleanFailure, BooleanOp};
    let op = match needed(args, "operation")? {
        "union" => BooleanOp::Union,
        "difference" => BooleanOp::Difference,
        "intersection" => BooleanOp::Intersection,
        other => return Err(format!("there is no boolean operation named {other}")),
    };
    let delete = args
        .get("delete_input")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let (object, source, tool) = (
        whole(args, "object")?,
        whole(args, "source")?,
        whole(args, "tool")?,
    );
    let made = model
        .mesh_boolean(bed, object, source, tool, op, delete)
        .map_err(|failure| match failure {
            BooleanFailure::Refused(why) => why.to_string(),
            BooleanFailure::Empty => tr(
                "The boolean operation leaves nothing of the selected parts: they do not overlap, or the tool covers the whole part",
            ),
            BooleanFailure::Failed { part, .. } => {
                let mut said = tr("Unable to perform boolean operation on selected parts");
                // A part that does not bound a volume is named, in the
                // reference's words for it (PerformCSGMeshBooleans.hpp,
                // the export's check of each part).
                if let Some(part) = part {
                    said.push('\n');
                    said.push_str(&fill(
                        &tr("Reason: part \"%1%\" does not bound a volume."),
                        &[&part],
                    ));
                }
                said
            }
        })?;
    let kept = (delete || op == BooleanOp::Union)
        && (model.objects().iter())
            .find(|each| each.id() == object)
            .is_some_and(|each| each.shape().part_ids().contains(&tool));
    Ok((made, kept))
}

/// A matrix as the page takes it: sixteen numbers, column by column.
fn matrix_json(transform: &Transform) -> Value {
    let mut numbers = Vec::with_capacity(16);
    for (row, values) in transform.rows.iter().enumerate() {
        numbers.extend_from_slice(values);
        numbers.push(if row == 3 { 1.0 } else { 0.0 });
    }
    json!(numbers)
}

/// How a cut was made, for the tool to be set up with it: its plane in
/// the scene and every setting it was made with (GLGizmoCut.cpp
/// `apply_recipe_to_gizmo`).
fn recipe_json(recipe: &edge_engine::CutRecipe, plane: &Transform) -> Value {
    let from = ["centred", "above", "below"][recipe.thickness_offset.min(2) as usize];
    // Where the recipe's coordinates are in the scene.
    let shift: [f64; 3] =
        std::array::from_fn(|axis| plane.rows[3][axis] - recipe.plane.rows[3][axis]);
    let connectors: Vec<Value> = recipe
        .connectors
        .iter()
        .map(|c| {
            let at: [f64; 3] = std::array::from_fn(|axis| c.pos[axis] + shift[axis]);
            let kind = match c.kind {
                1 => "dowel",
                2 => "snap",
                4 => "flexi",
                5 => "pin",
                6 => "tac",
                _ => "plug",
            };
            let extra = |name: &str| {
                c.extra
                    .iter()
                    .find(|(key, _)| key == name)
                    .map(|(_, value)| *value)
            };
            let flexi =
                (c.kind == 4).then(|| flexi_json(&edge_engine::flexi::from_attributes(extra)));
            let tac = (c.kind == 6)
                .then(|| tac_json(&edge_engine::tac::TacParams::from_attributes(extra)));
            let pin = (c.kind == 5).then(|| {
                pin_json(&edge_engine::pushfit::Pin::from_attributes(|name| {
                    c.extra
                        .iter()
                        .find(|(key, _)| key == name)
                        .map(|(_, value)| *value)
                }))
            });
            let style = ["prism", "frustum"]
                .get(c.style as usize)
                .copied()
                .unwrap_or("prism");
            let shape = ["triangle", "square", "hexagon", "circle"]
                .get(c.shape as usize)
                .copied()
                .unwrap_or("circle");
            json!({
                "at": at,
                "radius": c.radius,
                "height": c.height,
                "radius_tolerance": c.radius_tolerance,
                "height_tolerance": c.height_tolerance,
                "z_angle": c.z_angle,
                "type": kind,
                "style": style,
                "shape": shape,
                "pin": pin,
                "flexi": flexi,
                "tac": tac,
            })
        })
        .collect();
    json!({
        "plane": matrix_json(plane),
        "mode": if recipe.groove.is_some() { "dovetail" } else if recipe.drawn.is_some() { "drawn" } else { "planar" },
        "thickness": recipe.thickness,
        "thickness_from": from,
        "keep_upper": recipe.keep_upper,
        "keep_lower": recipe.keep_lower,
        "to_parts": recipe.keep_as_parts,
        "place_on_cut_upper": recipe.place_on_cut_upper,
        "place_on_cut_lower": recipe.place_on_cut_lower,
        "flip_upper": recipe.flip_upper,
        "flip_lower": recipe.flip_lower,
        "connectors": connectors,
        "sheet": recipe.sheet.as_ref().map(|sheet| json!({
            "nx": sheet.nx, "ny": sheet.ny, "half_u": sheet.half_u, "half_v": sheet.half_v,
            "z": sheet.values,
        })),
        "drawn": recipe.drawn.as_ref().map(drawn_json),
        "groove": recipe.groove.map(|g| json!({
            "depth": g.depth, "width": g.width, "flaps_angle": g.flaps_angle, "angle": g.angle,
            "depth_tolerance": g.depth_tolerance, "width_tolerance": g.width_tolerance,
            "count": g.count, "gap": g.gap, "plane_radius": g.plane_radius,
            "init": [g.depth_init, g.width_init, g.flaps_angle_init, g.angle_init],
        })),
    })
}

/// Filament numbers a call gives under `key`; none given is an empty list.
fn filament_order(value: Option<&Value>, key: &str) -> Result<Vec<u32>, String> {
    match value {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(value) => value
            .as_array()
            .and_then(|list| {
                list.iter()
                    .map(|item| item.as_u64().and_then(|n| u32::try_from(n).ok()))
                    .collect::<Option<Vec<u32>>>()
            })
            .ok_or_else(|| format!("{key} is not a list of filament numbers")),
    }
}

/// What a plate sets for itself, as `plate_settings` gives it: each left
/// out, or null, is the project's.
/// What a Precise Seam part is to ask for (`seam`, by the reference's name
/// for it), when `kind` is that and one is named.
fn seam_of(args: &Value, kind: PartKind) -> Result<Option<PreciseSeam>, String> {
    let named = text(args, "seam").filter(|_| kind == PartKind::PreciseSeam);
    (named.map(|name| {
        PreciseSeam::from_name(name).ok_or_else(|| format!("there is no seam type named {name}"))
    }))
    .transpose()
}

fn plate_settings_of(args: &Value) -> Result<PlateSettings, String> {
    let named = |key: &str| -> Result<Option<String>, String> {
        match args.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(text)) if text.is_empty() => Ok(None),
            Some(Value::String(text)) => Ok(Some(text.clone())),
            Some(other) => Err(format!("{key} cannot be {other}")),
        }
    };
    let spiral_mode = match args.get("spiral_mode") {
        None | Some(Value::Null) => None,
        Some(Value::Bool(on)) => Some(*on),
        Some(other) => return Err(format!("spiral_mode cannot be {other}")),
    };
    let other_layers_sequence = match args.get("other_layers_sequence") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(ranges)) => ranges
            .iter()
            .map(|range| {
                let layer = |key: &str| -> Result<u32, String> {
                    match range.get(key) {
                        // "End": to the last layer.
                        None | Some(Value::Null) if key == "end" => Ok(LAST_LAYER),
                        Some(value) => value
                            .as_u64()
                            .and_then(|n| u32::try_from(n).ok())
                            .filter(|n| *n <= LAST_LAYER)
                            .ok_or_else(|| super::i18n::tr("Please input layer value (>= 2).")),
                        None => Err(super::i18n::tr("Please input layer value (>= 2).")),
                    }
                };
                Ok(LayerSequence {
                    begin: layer("begin")?,
                    end: layer("end")?,
                    order: filament_order(range.get("order"), "order")?,
                })
            })
            .collect::<Result<_, String>>()?,
        Some(other) => return Err(format!("other_layers_sequence cannot be {other}")),
    };
    Ok(PlateSettings {
        bed_type: named("bed_type")?,
        print_sequence: named("print_sequence")?,
        spiral_mode,
        first_layer_sequence: filament_order(
            args.get("first_layer_sequence"),
            "first_layer_sequence",
        )?,
        other_layers_sequence,
    })
}

/// A plate's own settings as the page reads them.
pub(super) fn plate_settings_json(own: &PlateSettings) -> Value {
    json!({
        "bed_type": own.bed_type,
        "print_sequence": own.print_sequence,
        "spiral_mode": own.spiral_mode,
        "first_layer_sequence": own.first_layer_sequence,
        "other_layers_sequence": own
            .other_layers_sequence
            .iter()
            .map(|range| json!({
                "begin": range.begin,
                // "End" is no number to the page.
                "end": (range.end != LAST_LAYER).then_some(range.end),
                "order": range.order,
            }))
            .collect::<Vec<_>>(),
    })
}

/// The parts a call names under `parts`: each a number, or for
/// `part_transform` each `{ id, matrix }`.
fn part_places(args: &Value) -> Result<Vec<(u64, Transform)>, String> {
    args.get("parts")
        .and_then(Value::as_array)
        .filter(|list| !list.is_empty())
        .ok_or("parts was not given")?
        .iter()
        .map(|item| {
            let id = item
                .get("id")
                .and_then(Value::as_u64)
                .ok_or("a part's id was not given")?;
            Ok((
                id,
                transform_of(item.get("matrix").unwrap_or(&Value::Null))?,
            ))
        })
        .collect()
}

impl Session {
    /// Makes the edit `args` names to a model. `shown` is the plate the
    /// project is on.
    // What an edit needs beside the model differs from op to op; each is
    // given on its own rather than gathered for one op's sake.
    #[allow(clippy::too_many_arguments)]
    fn apply(
        model: &mut Model,
        bed: Option<&Bed>,
        shown: Option<u32>,
        args: &Value,
        added: &[Model],
        leave: &[u32],
        global: Option<&edge_config::Settings>,
        arrange: Option<&edge_engine::ArrangeOptions>,
    ) -> Result<Outcome, String> {
        let failed = |error: edge_engine::Failure| error.to_string();
        let plate = |args: &Value| -> Option<u32> {
            args.get("plate")
                .and_then(Value::as_u64)
                .and_then(|plate| u32::try_from(plate).ok())
        };
        let mut outcome = Outcome::default();
        match needed(args, "op")? {
            "transform" => {
                let name = text(args, "name").unwrap_or("Move Object");
                if !TRANSFORMS.contains(&name) {
                    return Err(format!("name cannot be {name}"));
                }
                let to = args
                    .get("copies")
                    .and_then(Value::as_array)
                    .filter(|list| !list.is_empty())
                    .ok_or("copies was not given")?
                    .iter()
                    .map(|item| {
                        let id = item
                            .get("id")
                            .and_then(Value::as_u64)
                            .ok_or("a copy's id was not given")?;
                        Ok((
                            id,
                            transform_of(item.get("matrix").unwrap_or(&Value::Null))?,
                        ))
                    })
                    .collect::<Result<Vec<_>, String>>()?;
                let stand = |model: &Model| -> Vec<_> {
                    (to.iter())
                        .map(|(id, _)| model.in_scene(bed, *id).map(|(at, _)| at.rows))
                        .collect()
                };
                let before = stand(model);
                if name == SNAPPED {
                    for (copy, scene) in &to {
                        if model.stand_snapped(bed, *copy, *scene).map_err(failed)? {
                            outcome.note = (model.objects().iter())
                                .find(|held| held.copies().iter().any(|one| one.id() == *copy))
                                .map(|held| {
                                    let tr = super::i18n::tr;
                                    let way = tr("snap to surface");
                                    super::i18n::fill(
                                        &tr(super::measure::LIFTED),
                                        &[&held.name(), &way],
                                    )
                                });
                        }
                    }
                } else {
                    model.set_transforms(bed, &to).map_err(failed)?;
                }
                // One raised off the bed that "Auto-Drop" has put back.
                outcome.unchanged = stand(model).iter().zip(&before).all(|pair| match pair {
                    (Some(now), Some(before)) => (now.iter().flatten())
                        .zip(before.iter().flatten())
                        .all(|(now, before)| (now - before).abs() < 1e-6),
                    _ => false,
                });
                outcome.name = name.to_owned();
            }
            "delete" => {
                model.remove(bed, &ids(args, "copies")?).map_err(failed)?;
                outcome.name = removed(args, "Delete selected");
            }
            "rename" => {
                model
                    .rename(bed, whole(args, "object")?, needed(args, "name")?)
                    .map_err(failed)?;
                outcome.name = "Rename Object".into();
            }
            // A row of the object list dragged to another's place
            // (GUI_ObjectList.cpp `OnDrop`): an object, or a part of one.
            "reorder" => {
                let (object, to) = (whole(args, "object")?, whole(args, "to")?);
                match args.get("part") {
                    Some(_) => model
                        .move_part(bed, object, whole(args, "part")?, to)
                        .map_err(failed)?,
                    None => model.move_object(object, to).map_err(failed)?,
                }
                outcome.name = "Object order changed".into();
            }
            // "Set as an individual object" (GUI_ObjectList.cpp
            // `split_instances`).
            "set_apart" => {
                model.set_apart(&ids(args, "copies")?).map_err(failed)?;
                outcome.name = "Instances to Separated Objects".into();
            }
            "auto_drop" => {
                let value = args
                    .get("value")
                    .and_then(Value::as_bool)
                    .ok_or("value was not given")?;
                model
                    .set_auto_drop(bed, &ids(args, "objects")?, value)
                    .map_err(failed)?;
                outcome.name = if value {
                    "Turn Auto-Drop on"
                } else {
                    "Turn Auto-Drop off"
                }
                .into();
            }
            // "Drop" of copies or of parts as they stand in one copy
            // (Selection.cpp `drop`), and the list's mark of a sunk object
            // (GUI_ObjectList.cpp, "Shift objects to bed").
            "drop" => {
                let copies = ids(args, "copies")?;
                if args.get("parts").is_some() {
                    let [copy] = copies[..] else {
                        return Err("parts are of one copy".into());
                    };
                    model
                        .drop_parts(bed, copy, &ids(args, "parts")?)
                        .map_err(failed)?;
                } else {
                    model.drop_to_bed(bed, &copies).map_err(failed)?;
                }
                outcome.name = match args.get("shift").and_then(Value::as_bool) {
                    Some(true) => "Shift objects to bed",
                    _ => "Move Object",
                }
                .into();
            }
            // "Assemble the selected objects to an object with multiple
            // parts" (GUI_ObjectList.cpp `merge`).
            "assemble" => {
                let made = model.assemble(bed, &ids(args, "copies")?).map_err(failed)?;
                outcome.made = vec![made];
                outcome.name = "Assemble".into();
            }
            // "Auto-Fit Assembly" (Plater.cpp `ultra_auto_assemble`).
            "auto_fit" => {
                let done = model.auto_fit(bed, &ids(args, "copies")?).map_err(failed)?;
                outcome.name = "Auto-Fit Assembly".into();
                outcome.unchanged = done.made.is_none();
                outcome.made = done.made.into_iter().collect();
                let mut note = super::i18n::tr("Auto-Fit: %1% attachment(s) merged into \"%2%\"")
                    .replace("%1%", &done.fitted.to_string())
                    .replace("%2%", &done.onto);
                if done.skipped > 0 {
                    note += &super::i18n::tr(", %1% skipped (no matching feature)")
                        .replace("%1%", &done.skipped.to_string());
                }
                outcome.note = Some(note);
            }
            // "Convert from inches", "Restore to inches" and the same for
            // meters, of objects or of parts of one (Plater.cpp
            // `convert_unit`).
            "convert_units" => {
                let unit = match needed(args, "unit")? {
                    "inches" => SourceUnit::Inches,
                    "meters" => SourceUnit::Metres,
                    other => return Err(format!("unit cannot be {other}")),
                };
                let back = args.get("back").and_then(Value::as_bool) == Some(true);
                let parts = match args.get("parts") {
                    Some(_) => Some(ids(args, "parts")?),
                    None => None,
                };
                model
                    .convert_units(bed, &ids(args, "objects")?, parts.as_deref(), unit, back)
                    .map_err(failed)?;
                outcome.name = match (unit, back) {
                    (SourceUnit::Inches, false) => "Convert from imperial units",
                    (SourceUnit::Inches, true) => "Revert conversion from imperial units",
                    (SourceUnit::Metres, false) => "Convert from meters",
                    (SourceUnit::Metres, true) => "Revert conversion from meters",
                }
                .into();
            }
            "printable" => {
                let value = args
                    .get("value")
                    .and_then(Value::as_bool)
                    .ok_or("value was not given")?;
                model
                    .set_printable(bed, &ids(args, "copies")?, value)
                    .map_err(failed)?;
                outcome.name = if value {
                    "Set Printable"
                } else {
                    "Set Unprintable"
                }
                .into();
            }
            "filament" => {
                let filament = whole(args, "filament")? as usize;
                model
                    .set_filament(bed, whole(args, "object")?, filament)
                    .map_err(failed)?;
                outcome.name = "Change Filament".into();
            }
            // By the keys 1 to 9 for the objects selected; 0 is "Default".
            "filaments" => {
                let filament = whole(args, "filament")? as usize;
                model
                    .set_filaments(
                        bed,
                        &ids(args, "objects")?,
                        (filament > 0).then_some(filament),
                    )
                    .map_err(failed)?;
                outcome.name = "Change Filaments".into();
            }
            "add" => {
                for file in added {
                    let made = model.import(bed, file, plate(args).or(shown));
                    outcome.made.extend(made.map_err(failed)?);
                }
                outcome.name = match added {
                    [_] => "Import Object",
                    _ => "Import Objects",
                }
                .into();
                outcome.note = outcome.beside(model);
            }
            "tower_move" => {
                outcome.name = super::towers::moved(model, bed, args)?.into();
            }
            "brim_ears" => {
                model
                    .set_brim_ears(bed, whole(args, "copy")?, &ears::ears_of(args)?)
                    .map_err(failed)?;
                outcome.name = ears::step_of(args)?.into();
            }
            "brim_ears_auto" => {
                if ears::auto(model, bed, args)? == 0 {
                    return Err("no corner of the first layer is that sharp".into());
                }
                outcome.name = "Auto generate brim ear".into();
            }
            "primitive_add" => {
                let size = primitives::size_of(args)?;
                outcome.made = model
                    .add_primitive(
                        bed,
                        plate(args).or(shown),
                        needed(args, "shape")?,
                        size.as_deref(),
                    )
                    .map_err(failed)?;
                outcome.name = "Add Primitive".into();
            }
            "clone" => {
                // CloneDialog.cpp: "Number of copies" and "Auto arrange
                // plate after cloning", the plate they are cloned on.
                let of = ids(args, "copies")?;
                let count = match args.get("count") {
                    None | Some(Value::Null) => 1,
                    Some(_) => usize::try_from(whole(args, "count")?)
                        .ok()
                        .filter(|count| (1..=MOST_CLONES).contains(count))
                        .ok_or("count is out of range")?,
                };
                let onto = plate(args)
                    .or_else(|| {
                        let first = of.first()?;
                        let holds = |held: &&edge_engine::ModelPlate| held.copies().contains(first);
                        model.plates().iter().find(holds).map(|held| held.id())
                    })
                    .or(shown);
                let locked =
                    (model.plates().iter()).any(|held| Some(held.id()) == onto && held.locked());
                let then = args.get("arrange").and_then(Value::as_bool) == Some(true);
                if let Some(onto) = onto.filter(|_| then && !locked) {
                    outcome.made = model
                        .clone_in_place(bed, &of, count, onto)
                        .map_err(failed)?;
                    let scope = edge_engine::ArrangeScope::Plate(onto);
                    outcome.note = arranged(model, bed, global, arrange, scope)?;
                } else {
                    for _ in 0..count {
                        let made = model.clone_copies(bed, &of, plate(args)).map_err(failed)?;
                        outcome.made.extend(made);
                    }
                    if then {
                        outcome.note = Some(super::i18n::tr(
                            "This plate is locked.\nCannot auto-arrange on this plate.",
                        ));
                    }
                }
                outcome.name = "Clone".into();
            }
            "add_plate" => {
                outcome.show = Some(model.add_plate(bed).map_err(failed)?);
                outcome.name = "add partplate".into();
            }
            "delete_plate" => {
                // Which plate is shown afterwards (PartPlate.cpp
                // `delete_plate`): the one before the plate shown when the
                // plate taken away is it or stands before it.
                let gone = plate(args).or(shown).ok_or("plate was not given")?;
                let ids: Vec<u32> = model.plates().iter().map(|plate| plate.id()).collect();
                let (at, on) = (
                    ids.iter().position(|id| *id == gone),
                    shown.and_then(|shown| ids.iter().position(|id| *id == shown)),
                );
                model.remove_plate(bed, gone).map_err(failed)?;
                outcome.show = match (at, on) {
                    (Some(at), Some(on)) if on >= at && on > 0 => Some(on as u32),
                    (Some(_), Some(on)) => Some(on as u32 + 1),
                    _ => None,
                };
                outcome.name = "delete partplate".into();
            }
            "arrange" => {
                // Every plate (`all`), the copies named (`copies`), or a
                // plate (the one shown when none is named), with the
                // options beside the Arrange button and the settings the
                // project is sliced with (ArrangeJob.cpp).
                let all = args.get("all").and_then(Value::as_bool).unwrap_or(false);
                let chosen = match args.get("copies") {
                    Some(Value::Array(_)) => Some(ids(args, "copies")?),
                    _ => None,
                };
                let scope = match (&chosen, all) {
                    (Some(copies), _) => edge_engine::ArrangeScope::Copies(copies),
                    (None, true) => edge_engine::ArrangeScope::All { leave },
                    (None, false) => edge_engine::ArrangeScope::Plate(
                        plate(args).or(shown).ok_or("plate was not given")?,
                    ),
                };
                outcome.note = arranged(model, bed, global, arrange, scope)?;
                outcome.name = "Arrange".into();
            }
            "orient" => {
                // "Auto orient" (Jobs/OrientJob.cpp): the plate named
                // ("Auto orient all objects on current plate", its icon,
                // "Auto Rotate"), or the objects of the copies named, or
                // with none named everything ("Auto orient all/selected
                // objects"); the support threshold angle of the settings
                // the project is sliced with.
                let chosen = match args.get("copies") {
                    Some(Value::Array(list)) if !list.is_empty() => ids(args, "copies")?,
                    Some(Value::Array(_)) | None => Vec::new(),
                    Some(_) => return Err("copies is not a list".into()),
                };
                let scope = match plate(args) {
                    Some(plate) if args.get("copies").is_none() => {
                        edge_engine::OrientScope::Plate(plate)
                    }
                    _ => edge_engine::OrientScope::Selected(&chosen),
                };
                let oriented = model
                    .orient(bed, global, scope)
                    .map_err(|error| super::i18n::tr(&error.to_string()))?;
                // The reference takes its snapshot before it knows; a turn
                // that changes nothing is no step here.
                outcome.unchanged = oriented.turned.is_empty();
                outcome.name = "Orient".into();
            }
            "mirror" => {
                let axis = match needed(args, "axis")? {
                    "x" => 0,
                    "y" => 1,
                    "z" => 2,
                    other => return Err(format!("axis cannot be {other}")),
                };
                model
                    .mirror(bed, &ids(args, "copies")?, axis)
                    .map_err(failed)?;
                outcome.name = "Mirror Object".into();
            }
            "split_objects" => {
                let object = whole(args, "object")?;
                let (made, dropped) =
                    match args.get("keep_heights").and_then(Value::as_bool) == Some(true) {
                        true => model.split_in_place(bed, object),
                        false => model.split_to_objects(bed, object),
                    }
                    .map_err(failed)?;
                outcome.made = made;
                // The reference leaves its modifiers and negative parts
                // out without a word (the notice is commented out in
                // Plater.cpp `split_object`); this says so, in the words
                // that notice had.
                if dropped {
                    outcome.note = Some(super::i18n::tr(
                        "All non-solid parts (modifiers) were deleted",
                    ));
                }
                outcome.name = "Split to Objects".into();
            }
            "split_parts" => {
                model
                    .split_to_parts(bed, whole(args, "object")?)
                    .map_err(failed)?;
                outcome.name = "Split to parts".into();
            }
            "lay_on_face" => {
                let normal = numbers(args, "normal")?;
                model
                    .lay_on_face(bed, whole(args, "copy")?, normal)
                    .map_err(failed)?;
                outcome.name = "Gizmo-Place on Face".into();
            }
            "part_filament" => {
                // 0 or null: "default", the object's.
                let filament = match args.get("filament") {
                    None | Some(Value::Null) => None,
                    Some(value) => {
                        Some(value.as_u64().ok_or("filament is not a whole number")? as usize)
                            .filter(|filament| *filament > 0)
                    }
                };
                model
                    .set_part_filament(bed, whole(args, "object")?, &ids(args, "parts")?, filament)
                    .map_err(failed)?;
                outcome.name = "Change Filament".into();
            }
            "part_rename" => {
                model
                    .rename_part(
                        bed,
                        whole(args, "object")?,
                        whole(args, "part")?,
                        needed(args, "name")?,
                    )
                    .map_err(failed)?;
                outcome.name = "Rename Part".into();
            }
            "part_delete" => {
                model
                    .remove_parts(bed, whole(args, "object")?, &ids(args, "parts")?)
                    .map_err(failed)?;
                outcome.name = removed(args, "Delete part");
            }
            // "Separate", and "Assemble Separately" for several.
            "part_separate" => {
                let (object, parts) = (whole(args, "object")?, ids(args, "parts")?);
                let (made, lifted) = model.separate(bed, object, &parts).map_err(failed)?;
                if lifted {
                    let name = (model.objects().iter())
                        .find(|held| held.copies().iter().any(|copy| made.contains(&copy.id())))
                        .map(|held| held.name().to_owned())
                        .unwrap_or_default();
                    outcome.note = Some(super::i18n::fill(
                        &super::i18n::tr(super::measure::LIFTED),
                        &[&name, &super::i18n::tr("Assemble Separately")],
                    ));
                }
                outcome.made = made;
                outcome.name = "Assemble Separately".into();
            }
            // "Merge into Single Part": the part made is the one to select.
            "part_merge" => {
                let (object, parts) = (whole(args, "object")?, ids(args, "parts")?);
                outcome.part = Some(model.merge_parts(bed, object, &parts).map_err(failed)?);
                outcome.name = "Merge".into();
            }
            // "Apply Transform..." (Plater.cpp `apply_transformation`).
            "apply_transform" => {
                let says = |key: &str| args.get(key).and_then(Value::as_bool).unwrap_or(false);
                let of_parts = args.get("parts").is_some();
                let how = Applied {
                    rotation: says("rotation"),
                    scale: says("scale"),
                    position: of_parts && says("position"),
                };
                let done = if of_parts {
                    let (object, parts) = (whole(args, "object")?, ids(args, "parts")?);
                    model.apply_part_transform(bed, object, &parts, how)
                } else {
                    model.apply_transform(bed, &ids(args, "copies")?, how)
                };
                if !done.map_err(failed)? {
                    outcome.unchanged = true;
                    outcome.note = Some(super::i18n::tr("There was nothing to apply"));
                }
                outcome.name = match (how.position, how.rotation, how.scale) {
                    (true, false, false) => "Apply position",
                    (true, ..) => "Apply transform",
                    (_, true, true) => "Apply rotation and scale",
                    (_, true, false) => "Apply rotation",
                    _ => "Apply scale",
                }
                .into();
            }
            // "Override paint": inside these modifiers their filament takes
            // the place of what is painted (GUI_Factories.cpp
            // `toggle_override_paint`).
            "override_paint" => {
                let object = whole(args, "object")?;
                let on =
                    (args.get("value").and_then(Value::as_bool)).ok_or("value was not given")?;
                let change = [("override_paint".to_owned(), on.then(|| "1".to_owned()))];
                for part in ids(args, "parts")? {
                    let modifier = (model.objects().iter())
                        .find(|held| held.id() == object)
                        .and_then(|held| {
                            let at = held.shape().part_ids().iter().position(|id| *id == part)?;
                            held.shape().parts().get(at)
                        })
                        .is_some_and(|part| part.kind == PartKind::Modifier);
                    if !modifier {
                        return Err("only a modifier overrides paint".into());
                    }
                    (model.set_part_settings(bed, object, part, &change)).map_err(failed)?;
                }
                let name = if on {
                    "Override paint on"
                } else {
                    "Override paint off"
                };
                outcome.name = name.into();
            }
            "part_transform" => {
                let name = text(args, "name").unwrap_or("Move Object");
                if !TRANSFORMS.contains(&name) {
                    return Err(format!("name cannot be {name}"));
                }
                model
                    .set_part_transforms(bed, whole(args, "object")?, &part_places(args)?)
                    .map_err(failed)?;
                outcome.name = name.to_owned();
            }
            "part_mirror" => {
                let axis = match needed(args, "axis")? {
                    "x" => 0,
                    "y" => 1,
                    "z" => 2,
                    other => return Err(format!("axis cannot be {other}")),
                };
                model
                    .mirror_parts(bed, whole(args, "copy")?, &ids(args, "parts")?, axis)
                    .map_err(failed)?;
                outcome.name = "Mirror Object".into();
            }
            "part_split" => {
                model
                    .split_part(bed, whole(args, "object")?, whole(args, "part")?)
                    .map_err(failed)?;
                outcome.name = "Split to parts".into();
            }
            // One part, or every painted one of the object.
            "split_by_colour" => {
                let global = global.ok_or("the project's settings were not given")?;
                let id = whole(args, "object")?;
                let object = (model.objects().iter())
                    .find(|object| object.id() == id)
                    .ok_or("there is no such object")?;
                let parts = match args.get("part") {
                    Some(_) => vec![whole(args, "part")?],
                    None => (object.shape().part_ids().iter().enumerate())
                        .filter(|(at, _)| object.shape().part_is_painted(*at))
                        .map(|(_, part)| *part)
                        .collect(),
                };
                if parts.is_empty() {
                    return Err("The part has no painted colours.".into());
                }
                let depth = args.get("depth").and_then(Value::as_f64);
                if depth.is_some_and(|depth| !(depth > 0.0 && depth.is_finite())) {
                    return Err("the depth has to be more than nothing".into());
                }
                let mut notes: Vec<String> = Vec::new();
                for part in parts {
                    let more =
                        (model.split_by_colour(bed, id, part, depth, global)).map_err(failed)?;
                    notes.extend(more);
                }
                let mut told = std::collections::BTreeSet::new();
                notes.retain(|note| told.insert(note.clone()));
                outcome.note = (!notes.is_empty()).then(|| notes.join("\n"));
                outcome.name = "Split by painted colour".into();
            }
            "part_type" => {
                let kind = needed(args, "kind")?;
                let kind = kind_of(kind)
                    .ok_or_else(|| format!("there is no kind of part named {kind}"))?;
                let (object, parts) = (whole(args, "object")?, ids(args, "parts")?);
                if !matches!(kind, PartKind::Normal | PartKind::Modifier) {
                    support_groups::leave(model, bed, object, &parts)?;
                }
                match seam_of(args, kind)? {
                    Some(seam) => model.set_seam_type(bed, object, &parts, seam),
                    None => model.set_part_kind(bed, object, &parts, kind),
                }
                .map_err(failed)?;
                outcome.name = "Change part type".into();
            }
            "part_add" => {
                let object = whole(args, "object")?;
                let kind = needed(args, "kind")?;
                let kind = kind_of(kind)
                    .ok_or_else(|| format!("there is no kind of part named {kind}"))?;
                let part = match (added.first(), text(args, "shape")) {
                    (Some(file), _) => {
                        outcome.name = if kind == PartKind::Normal {
                            "Load Part"
                        } else {
                            "Load Modifier"
                        }
                        .into();
                        model.add_from(bed, object, file, kind)
                    }
                    (None, Some(shape)) => {
                        outcome.name = "Add primitive".into();
                        let copy = args.get("copy").and_then(Value::as_u64);
                        let size = primitives::size_of(args)?;
                        model.add_generic(bed, object, copy, kind, shape, size.as_deref())
                    }
                    (None, None) => return Err("path or shape was not given".into()),
                };
                let part = part.map_err(failed)?;
                // Where it goes in the object, and how large, when the call
                // says so (an agent's tool): in the one step.
                if let Some(matrix) = args.get("matrix") {
                    let to = [(part, transform_of(matrix)?)];
                    (model.set_part_transforms(bed, object, &to)).map_err(failed)?;
                }
                if let Some(seam) = seam_of(args, kind)?.filter(|seam| *seam != PreciseSeam::Center)
                {
                    (model.set_seam_type(bed, object, &[part], seam)).map_err(failed)?;
                }
                outcome.part = Some(part);
            }
            // What is done to a plate as a plate. The steps' names are the
            // reference's where it takes a snapshot (Plater.cpp
            // `rename_plate`, `select_plate_by_hover_id`); it takes none
            // for the plate's own settings or for duplicating a plate,
            // which are named here for the dialog and the menu.
            "plate_rename" => {
                let id = plate(args).or(shown).ok_or("plate was not given")?;
                let name = args
                    .get("name")
                    .and_then(Value::as_str)
                    .ok_or("name was not given")?;
                let was = model.plates().iter().find(|held| held.id() == id);
                outcome.unchanged = was.is_some_and(|held| held.name() == name);
                model.rename_plate(id, name).map_err(failed)?;
                outcome.name = "Rename Plate".into();
            }
            "plate_lock" => {
                let id = plate(args).or(shown).ok_or("plate was not given")?;
                let value = args
                    .get("value")
                    .and_then(Value::as_bool)
                    .ok_or("value was not given")?;
                let was = model.plates().iter().find(|held| held.id() == id);
                outcome.unchanged = was.is_some_and(|held| held.locked() == value);
                model.lock_plate(id, value).map_err(failed)?;
                outcome.name = "lock partplate".into();
            }
            "plate_settings" => {
                let id = plate(args).or(shown).ok_or("plate was not given")?;
                let own = plate_settings_of(args)?;
                let was = model.plates().iter().find(|held| held.id() == id);
                outcome.unchanged = was.is_some_and(|held| held.settings() == own);
                model.set_plate_settings(id, &own).map_err(failed)?;
                outcome.name = "Plate Settings".into();
            }
            "plate_front" => {
                let id = plate(args).or(shown).ok_or("plate was not given")?;
                model.move_plate_to_front(bed, id).map_err(failed)?;
                // The plate moved is the one shown (Plater.cpp
                // `select_plate_by_hover_id`, `select_plate(0)`).
                outcome.show = Some(1);
                outcome.name = "move plate to the front".into();
            }
            "plate_duplicate" => {
                let id = plate(args).or(shown).ok_or("plate was not given")?;
                let (new, made) = model.duplicate_plate(bed, id).map_err(failed)?;
                outcome.show = Some(new);
                outcome.made = made;
                outcome.name = "Duplicate Current Plate".into();
            }
            "cut" => {
                let options = cut_options(args)?;
                let plane = transform_of(args.get("plane").unwrap_or(&Value::Null))?;
                let done = model
                    .cut(bed, whole(args, "copy")?, &plane, &options)
                    .map_err(|error| super::i18n::tr(&error.to_string()))?;
                outcome.made = done.made;
                if done.open > 0 {
                    outcome.note = Some(super::i18n::fill(
                        &super::i18n::tr(
                            "The object is open where it was cut: %d of the cut's outlines could not be closed.",
                        ),
                        &[&done.open.to_string()],
                    ));
                }
                // A curved cut with a side the surface leaves empty
                // (GLGizmoCut.cpp `perform_cut`).
                if let Some([upper, lower]) = done.empty
                    && (upper || lower)
                {
                    let which = match (upper, lower) {
                        (true, true) => super::i18n::tr("both sides"),
                        (true, false) => super::i18n::tr("the upper side"),
                        _ => super::i18n::tr("the lower side"),
                    };
                    outcome.note = Some(super::i18n::fill(
                        &super::i18n::tr(
                            "Cut: the surface does not cross the part on %1%, so that half is empty.",
                        ),
                        &[&which],
                    ));
                }
                // Where the pins went, and whether any came out without
                // its slit (GLGizmoCut.cpp `perform_cut`).
                if done.pins > 0 {
                    let words = if done.pins == done.pins_lying {
                        "%1% pin(s) added beside the object (print lying flat)."
                    } else if done.pins_lying == 0 {
                        "%1% pin(s) added beside the object (print upright)."
                    } else {
                        "%1% pin(s) added beside the object."
                    };
                    let mut note =
                        super::i18n::fill(&super::i18n::tr(words), &[&done.pins.to_string()]);
                    if done.pin_slot_failures > 0 {
                        note.push(' ');
                        note.push_str(&super::i18n::fill(
                            &super::i18n::tr(
                                "%1% pin(s) could not be slit and were made without a slot.",
                            ),
                            &[&done.pin_slot_failures.to_string()],
                        ));
                    }
                    outcome.note = Some(match outcome.note.take() {
                        Some(before) => format!("{before} {note}"),
                        None => note,
                    });
                }
                outcome.name = "Cut by Plane".into();
            }
            // "Invalidate cut info", for every piece of the object's cut.
            "cut_forget" => {
                model.forget_cut(whole(args, "object")?).map_err(failed)?;
                outcome.name = "Invalidate cut info".into();
            }
            "cut_edit" => {
                let edit = model
                    .cut_edit(bed, whole(args, "copy")?)
                    .map_err(|error| super::i18n::tr(&error.to_string()))?;
                outcome.made = vec![edit.copy];
                let mut recipe = recipe_json(&edit.recipe, &edit.plane);
                recipe["missing"] = json!(edit.missing);
                outcome.recipe = Some(recipe);
                // GLGizmoCut.cpp `begin_reedit`.
                outcome.note = edit.unpainted.then(|| {
                    super::i18n::tr(
                        "Edit cut: the painting on the cut parts could not be matched to the uncut part, so it was dropped. Cancel keeps the painted parts.",
                    )
                });
                outcome.name = "Edit cut".into();
            }
            // "Mesh Boolean" (GLGizmoMeshBoolean.cpp `run_boolean`,
            // `generate_new_volume`): the result is selected after.
            "mesh_boolean" => {
                let (part, kept) = mesh_boolean(model, bed, args)?;
                outcome.part = Some(part);
                // The tool was the object's last printed part: the
                // boolean stands and the part stays, as the reference's
                // delete refuses it (`del_subobject_from_object`).
                if kept {
                    outcome.note = Some(super::i18n::tr(
                        "Deleting the last solid part is not allowed.",
                    ));
                }
                outcome.name = "Mesh Boolean".into();
            }
            // "Mesh boolean" of the object menu (GUI_ObjectList.cpp
            // `ObjectList::boolean`): the object's
            // parts made one; said when only its printed parts were kept
            // (Plater.cpp `combine_mesh_fff`).
            "mesh_boolean_object" => {
                use super::i18n::{fill, tr};
                use edge_engine::{BooleanInputError as InputError, ObjectBoolean};
                let done = model
                    .mesh_boolean_object(bed, whole(args, "object")?)
                    .map_err(|why| tr(&why.to_string()))?;
                if let ObjectBoolean::PositiveOnly { part } = done {
                    let mut said = tr(
                        "Unable to perform boolean operation on model meshes. Only positive parts will be kept. You may fix the meshes and try again.",
                    );
                    let reason = part.map(|(name, error)| {
                        let words = match error {
                            InputError::Empty => "Reason: part \"%1%\" is empty.",
                            InputError::NotFinite | InputError::NotClosed => {
                                "Reason: part \"%1%\" does not bound a volume."
                            }
                            InputError::SelfIntersecting => {
                                "Reason: part \"%1%\" has self intersection."
                            }
                        };
                        fill(&tr(words), &[&name])
                    });
                    if let Some(reason) = reason {
                        said.push(' ');
                        said.push_str(&reason);
                    }
                    outcome.note = Some(said);
                }
                outcome.name = "boolean".into();
            }
            // An object's, a part's or a height range's own settings, and
            // the height ranges (settings/items.rs).
            op if items::OPS.contains(&op) => {
                let global = global.ok_or("the project's settings were not given")?;
                match items::apply(model, bed, op, args, global)? {
                    Some(name) => outcome.name = name,
                    None => outcome.unchanged = true,
                }
            }
            other => return Err(format!("there is no edit named {other}")),
        }
        Ok(outcome)
    }

    /// The project and its scene as they are, which is what every call
    /// here answers.
    pub(super) fn edited(&self, id: u32, more: Value) -> Result<Value, String> {
        let stage = self.stage_of(&json!({ "project": id }))?;
        let scene = self.scene_for(&stage);
        let state = lock(&self.state);
        let at = state
            .index_of(id)
            .ok_or_else(|| format!("there is no project {id}"))?;
        let mut answer = json!({ "project": state.projects[at].detail(), "scene": scene });
        if let (Some(answer), Value::Object(more)) = (answer.as_object_mut(), more) {
            answer.extend(more);
        }
        Ok(answer)
    }

    pub(super) fn edit_json(&self, name: &str, args: &Value) -> Result<Value, String> {
        match name {
            "scene_edit" => self.scene_edit(args),
            "reload_files" => self.reload_files(args),
            "undo" | "redo" => self.step(args, name == "undo"),
            "scene_faces" => self.scene_faces(args),
            "scene_face_at" => self.scene_face_at(args),
            "scene_surface_at" => self.scene_surface_at(args),
            "split_asks" => self.split_asks(args),
            "plate_vase_asks" => self.plate_vase_asks(args),
            "cut_section" => self.cut_section(args),
            "cut_pick" => self.cut_pick(args),
            "cut_parts" => self.cut_parts(args),
            "cut_recipe" => self.cut_recipe(args),
            "cut_pin" => Ok(cut_pin(args)),
            "cut_flexi" => Ok(cut_flexi(args)),
            "cut_tac" => Ok(cut_tac(args)),
            "cut_preview" => self.cut_preview(args),
            "cut_draw" => self.cut_draw(args),
            "cut_draw_hits" => self.cut_draw_hits(args),
            "cut_place" => self.cut_place(args),
            "cut_snap" => {
                let stage = self.stage_of(args)?;
                let file = stage.file.as_ref().ok_or("the project has no model")?;
                let plane = transform_of(args.get("plane").unwrap_or(&Value::Null))?;
                let distance = file
                    .model
                    .cut_snap(
                        stage.bed().as_ref(),
                        whole(args, "copy")?,
                        &plane,
                        numbers(args, "point")?,
                    )
                    .map_err(|e| e.to_string())?;
                Ok(json!({ "distance": distance }))
            }
            "fill_bed" => self.fill_bed(args),
            "scale_to_volume" => self.scale_to_volume(args),
            other => Err(format!("there is no call named {other}")),
        }
    }

    /// Makes one edit to a project's model.
    fn scene_edit(&self, args: &Value) -> Result<Value, String> {
        let stage: Stage = self.stage_of(args)?;
        let bed = stage.bed();
        // A file to add is read before anything is changed, with the
        // session free to answer other calls.
        let mut notice = None;
        // What was changed of the files brought in.
        let mut said: Vec<String> = Vec::new();
        let mut taken = |path: &str| -> Result<Opened, String> {
            let opened = self.open_model(Path::new(path), args)?;
            notice = super::step::notice(Path::new(path), opened.notes());
            Ok(opened)
        };
        let brought = args.get("brought").and_then(Value::as_u64);
        let added = match (needed(args, "op")?, text(args, "path"), brought) {
            // Files read and asked about before (bringing.rs).
            ("add", _, Some(id)) => {
                let mut brought = self.brought(id)?;
                notice = brought.notice.take();
                said = std::mem::take(&mut brought.said);
                brought.models().to_vec()
            }
            ("add", Some(path), None) => vec![Model::from(taken(path)?.as_added())],
            ("part_add", Some(path), _) => vec![Model::from(taken(path)?)],
            ("add", None, None) => return Err("path was not given".into()),
            _ => Vec::new(),
        };
        let mut model = match &stage.file {
            Some(file) => file.model.clone(),
            None => Model::new(),
        };
        // What its file has on a plate and stands wholly off it is on none
        // from the first edit on, as it is shown and printed.
        model.take_off_strays(bed.as_ref());
        // A plate's own bed type is one the printer takes (the dialog
        // offers no other: PlateSettingsDialog.cpp, `allowed_bed_types`).
        if needed(args, "op")? == "plate_settings"
            && let Some(bed) = text(args, "bed_type")
            && let Some(printer) = stage.printer.as_deref()
            && !super::plates_for(printer, None).takes(bed)
        {
            return Err(format!(
                "the printer chosen does not take a {bed} of a plate's own"
            ));
        }
        // Arranging every plate leaves alone, besides the locked ones, a
        // plate whose own print sequence is not the project's
        // (ArrangeJob.cpp `prepare_all`).
        let leave: Vec<u32> = if needed(args, "op")? == "arrange"
            && args.get("all").and_then(Value::as_bool) == Some(true)
        {
            let global = self.print_sequence(stage.id)?;
            model
                .plates()
                .iter()
                .filter(|plate| {
                    plate
                        .settings()
                        .print_sequence
                        .is_some_and(|own| own != global)
                })
                .map(|plate| plate.id())
                .collect()
        } else {
            Vec::new()
        };
        let arranges = match needed(args, "op")? {
            "arrange" | "fill_bed" => true,
            "clone" => args.get("arrange").and_then(Value::as_bool) == Some(true),
            _ => false,
        };
        let (global, arrange) = if arranges {
            let (options, global) = self.arrange_choice(stage.id)?;
            (Some(global), Some(options))
        } else if items::OPS.contains(&needed(args, "op")?)
            || needed(args, "op")? == "split_by_colour"
        {
            (Some(self.items_global(stage.id)?), None)
        } else if needed(args, "op")? == "orient" {
            // Without a printer chosen, the model's own settings or the
            // reference's defaults.
            (self.items_global(stage.id).ok(), None)
        } else {
            (None, None)
        };
        let op = needed(args, "op")?;
        let mut outcome = if support_groups::OPS.contains(&op) {
            let global = self.items_global(stage.id)?;
            let sets = self.support_sets_kept();
            let (name, note) =
                support_groups::apply(&mut model, bed.as_ref(), op, args, &global, &sets)?;
            Outcome {
                name: name.unwrap_or_default().to_owned(),
                note,
                unchanged: name.is_none(),
                ..Outcome::default()
            }
        } else if op == super::plate_towers::MOVE {
            self.move_plate_tower(&mut model, args)?;
            Outcome {
                name: "Move Object".into(),
                ..Outcome::default()
            }
        } else if op == super::arrangement::EDIT {
            let changed = self.arrange_plate(&mut model, args)?;
            Outcome {
                name: super::arrangement::TITLE.into(),
                unchanged: !changed,
                ..Outcome::default()
            }
        } else if op == super::plate_towers::TURN {
            let turned = self.turn_plate_towers(&mut model, args)?;
            Outcome {
                name: "Gizmo-Rotate".into(),
                unchanged: turned.is_none(),
                turned,
                ..Outcome::default()
            }
        } else if op == "paste" {
            self.paste(&mut model, bed.as_ref(), stage.plate, args)?
        } else if op == "fill_bed" {
            let (Some(global), Some(options)) = (&global, &arrange) else {
                return Err("no printer is chosen".into());
            };
            let kept = self.fill_kept();
            let made = fill_bed::apply(
                &mut model,
                bed.as_ref(),
                stage.plate,
                args,
                global,
                options,
                &kept,
            )?;
            self.fill_keep(args)?;
            let none = made.is_empty();
            Outcome {
                name: "Arrange".into(),
                note: none
                    .then(|| super::i18n::tr("There is no room for another copy on this plate.")),
                unchanged: none,
                made,
                ..Outcome::default()
            }
        } else if op == "scale_to_volume" {
            let fit = self.volume_fit(args)?;
            let changed = fit_volume::apply(&mut model, &stage, args, &fit)?;
            self.volume_fit_keep(&fit)?;
            Outcome {
                name: "Scale To Fit".into(),
                unchanged: !changed,
                ..Outcome::default()
            }
        } else if align::OPS.contains(&op) {
            align::apply(&mut model, &stage, args)?
        } else if color_pattern::OPS.contains(&op) {
            let (global, filaments) = items::global(self, stage.id)?;
            let (name, note) =
                color_pattern::apply(&mut model, bed.as_ref(), op, args, &global, filaments)?;
            Outcome {
                name: name.unwrap_or_default().to_owned(),
                note,
                unchanged: name.is_none(),
                ..Outcome::default()
            }
        } else if reloading::OPS.contains(&op) {
            let done = self.reload_edit(&mut model, bed.as_ref(), op, args)?;
            notice = done.notice;
            Outcome {
                name: done.name.unwrap_or_default().to_owned(),
                note: done.note,
                unchanged: done.name.is_none(),
                ..Outcome::default()
            }
        } else {
            Self::apply(
                &mut model,
                bed.as_ref(),
                stage.plate,
                args,
                &added,
                &leave,
                global.as_ref(),
                arrange.as_ref(),
            )?
        };
        if !said.is_empty() {
            said.splice(..0, outcome.note.take());
            outcome.note = Some(said.join("\n"));
        }
        if outcome.unchanged {
            let mut answer =
                json!({ "done": null, "made": [], "note": outcome.note, "part": null });
            if let Some(notice) = notice {
                answer["notice"] = notice;
            }
            return self.edited(stage.id, answer);
        }
        // A plate that is a vase by a setting of its own has its objects
        // print as one: those on it once the person said yes, and each
        // that comes onto it.
        let was = stage.file.as_ref().map(|file| &file.model);
        let vase = op == "plate_settings";
        let asked = vase && args.get("vase").and_then(Value::as_bool) == Some(true);
        if (asked || !vase && plate_vase::brought(was, &model))
            && let Ok(global) = self.items_global(stage.id)
        {
            let named = (args.get("plate").and_then(Value::as_u64))
                .and_then(|plate| u32::try_from(plate).ok())
                .or(stage.plate);
            if let Some(plate) = named.filter(|_| asked) {
                plate_vase::suit_plate(&mut model, bed.as_ref(), &global, plate)?;
            } else if let Some(told) =
                plate_vase::suit_arrivals(was, &mut model, bed.as_ref(), &global)?
            {
                notice.get_or_insert(told);
            }
        }
        let next = Arc::new(File::of(model));
        {
            let mut state = lock(&self.state);
            let at = state
                .index_of(stage.id)
                .ok_or_else(|| format!("there is no project {}", stage.id))?;
            let project = &mut state.projects[at];
            // The model the edit was made to must still be the project's.
            let still = match (&project.file, &stage.file) {
                (Some(now), Some(then)) => Arc::ptr_eq(now, then),
                (None, None) => true,
                _ => false,
            };
            if !still {
                return Err("the project changed meanwhile; nothing was done".into());
            }
            let mut before = project.file.replace(next);
            // The cut made of a cut put back ("Edit cut...") is one step
            // with putting it back, so one undo brings the halves back
            // (GUI_ObjectList.cpp `edit_cut`: one snapshot for the whole).
            if text(args, "amend") == Some("Edit cut")
                && project.history.amend("Edit cut", &mut before)
            {
                outcome.name = "Edit cut".into();
            }
            push_step(project, &outcome.name, before, None);
            if let Some(turned) = outcome.turned.take() {
                let before = turned.swap(project);
                if let Some(step) = project.history.undo.last_mut() {
                    step.turned = Some(before);
                }
            }
            // A model added lets the calibration go, as the reference's
            // `load_files` does ("ugly fix so we can exist pa calib mode").
            if text(args, "op") == Some("add") {
                project.calibration = None;
            }
            if let (Some(tool), Some(step)) =
                (args.get("tool_state"), project.history.undo.last_mut())
            {
                step.tool = Some(tool.clone());
            }
            if let Some(show) = outcome.show
                && project
                    .file
                    .as_ref()
                    .is_some_and(|file| file.plates.iter().any(|plate| plate.id == show))
            {
                project.plate = Some(show);
            }
        }
        let mut answer = json!({ "done": outcome.name, "made": outcome.made, "note": outcome.note, "part": outcome.part, "parts": outcome.parts, "recipe": outcome.recipe });
        if let Some(notice) = notice {
            answer["notice"] = notice;
        }
        self.edited(stage.id, answer)
    }

    /// A curved cut's preview (the reference's cut face while the surface
    /// is bent): the halves the cut as `args` gives it would make, worked
    /// out by the booleans, the one asked for before stopped. Answers
    /// `{ id, triangles: [upper, lower] }`, the meshes then from
    /// `cut_preview_mesh`; "stopped" when a later one took its place.
    fn cut_preview(&self, args: &Value) -> Result<Value, String> {
        let stage = self.stage_of(args)?;
        let bed = stage.bed();
        let file = stage.file.as_ref().ok_or("the project has no model")?;
        let copy = whole(args, "copy")?;
        let plane = transform_of(args.get("plane").unwrap_or(&Value::Null))?;
        let options = cut_options(args)?;
        if options.sheet.is_none() && options.drawn.is_none() {
            return Err("there is no surface to cut by".into());
        }
        let key = Arc::as_ptr(file) as usize;
        let cancel = edge_engine::BooleanCancel::new();
        let (id, prepared) = {
            let mut previews = lock(&self.cut_preview);
            if let Some(running) = previews.running.take() {
                running.cancel();
            }
            previews.running = Some(cancel.clone());
            previews.asked += 1;
            let prepared = match &previews.prepared {
                Some((held, held_copy, prepared)) if *held == key && *held_copy == copy => {
                    Some(prepared.clone())
                }
                _ => None,
            };
            (previews.asked, prepared)
        };
        let prepared = match prepared {
            Some(prepared) => prepared,
            None => {
                let made = Arc::new(
                    file.model
                        .cut_prepared(bed.as_ref(), copy)
                        .map_err(|error| super::i18n::tr(&error.to_string()))?,
                );
                lock(&self.cut_preview).prepared = Some((key, copy, made.clone()));
                made
            }
        };
        let made = file.model.cut_preview(
            bed.as_ref(),
            copy,
            &plane,
            &options,
            &prepared,
            Some(&cancel),
        );
        let mut previews = lock(&self.cut_preview);
        if cancel.is_cancelled() || previews.asked != id {
            return Err("stopped".into());
        }
        previews.running = None;
        let meshes = made.map_err(|error| super::i18n::tr(&error.to_string()))?;
        let triangles = [meshes[0].triangles.len(), meshes[1].triangles.len()];
        previews.last = Some((id, meshes));
        Ok(json!({ "id": id, "triangles": triangles }))
    }

    /// Where connectors stand on a bent or a drawn surface: `connectors` as
    /// the cut takes them, and `ray` (`{ from, toward }`, in the scene) for
    /// where a line of sight meets the cut face through the part; its
    /// `index` puts that connector there first. Answers
    /// `{ point, stands }`, a stand `{ at, axes, inside, clear, deviation,
    /// tilt, faces, relief, why }` in the scene, `why` what the cut would
    /// say of it.
    fn cut_place(&self, args: &Value) -> Result<Value, String> {
        let stage = self.stage_of(args)?;
        let bed = stage.bed();
        let file = stage.file.as_ref().ok_or("the project has no model")?;
        let copy = whole(args, "copy")?;
        let plane = transform_of(args.get("plane").unwrap_or(&Value::Null))?;
        let mut options = cut_options(args)?;
        let part = |key: &str| args.get(key).unwrap_or(&Value::Null).to_string();
        let key = format!(
            "{}|{copy}|{}",
            Arc::as_ptr(file) as usize,
            ["plane", "sheet", "drawn", "thickness", "thickness_from"]
                .map(part)
                .join("|"),
        );
        let held = lock(&self.cut_preview)
            .standing
            .as_ref()
            .filter(|(of, _)| *of == key)
            .map(|(_, standing)| standing.clone());
        let standing = match held {
            Some(standing) => standing,
            None => {
                let made = file
                    .model
                    .cut_standing(bed.as_ref(), copy, &plane, &options)
                    .map_err(|error| super::i18n::tr(&error.to_string()))?
                    .map(Arc::new)
                    .ok_or("there is no surface to place connectors on")?;
                lock(&self.cut_preview).standing = Some((key, made.clone()));
                made
            }
        };
        let point = match args.get("ray") {
            None | Some(Value::Null) => None,
            Some(ray) => {
                let point = standing.pick(numbers(ray, "from")?, numbers(ray, "toward")?);
                let index = ray.get("index").and_then(Value::as_u64);
                if let (Some(point), Some(index)) = (point, index) {
                    options
                        .connectors
                        .get_mut(index as usize)
                        .ok_or("there is no connector of that number")?
                        .at = point;
                }
                point
            }
        };
        let turned = |v: [f64; 3]| -> [f64; 3] {
            std::array::from_fn(|axis| (0..3).map(|row| v[row] * plane.rows[row][axis]).sum())
        };
        let stands: Vec<Value> = options
            .connectors
            .iter()
            .map(|connector| {
                let stand = standing.stand(connector.at, connector);
                json!({
                    "at": plane.apply(stand.at),
                    "axes": stand.axes.map(turned),
                    "inside": stand.on && stand.inside,
                    "flat": stand.deviation <= edge_engine::standing::MAX_DEVIATION,
                    "clear": stand.clear,
                    "deviation": stand.deviation,
                    "tilt": stand.tilt,
                    "faces": stand.faces,
                    "relief": stand.relief(),
                    "why": connector.refused_on(&stand).map(super::i18n::tr),
                })
            })
            .collect();
        Ok(json!({ "point": point, "stands": stands }))
    }

    /// How a copy's object was cut, when the cut was kept editable, set
    /// up on `onto` ("Copy cut to..."; the copy itself when not given).
    fn cut_recipe(&self, args: &Value) -> Result<Value, String> {
        let stage = self.stage_of(args)?;
        let bed = stage.bed();
        let file = stage.file.as_ref().ok_or("the project has no model")?;
        let copy = whole(args, "copy")?;
        let onto = args.get("onto").and_then(Value::as_u64).unwrap_or(copy);
        let (recipe, plane) = file
            .model
            .cut_copied(bed.as_ref(), copy, onto)
            .map_err(|error| super::i18n::tr(&error.to_string()))?;
        Ok(recipe_json(&recipe, &plane))
    }

    /// The faces a copy can be laid on ("Lay on face"), largest first: each
    /// with its outward normal in the object's own coordinates (what
    /// `lay_on_face` takes), its area at the printed size, and the outline
    /// to draw over it, also in the object's own coordinates.
    /// What to ask before an `object` is split into objects: `title` and
    /// `text`, null where no piece of it stands in the air. Yes is
    /// `split_objects` with `keep_heights`.
    fn split_asks(&self, args: &Value) -> Result<Value, String> {
        let stage = self.stage_of(args)?;
        let object = whole(args, "object")?;
        let bed = stage.bed();
        let asks =
            (stage.file.as_ref()).is_some_and(|file| file.model.split_drops(bed.as_ref(), object));
        let tr = super::i18n::tr;
        Ok(match asks {
            true => json!({
                "title": tr("Object with floating parts was detected"),
                "text": tr("Disable Auto-Drop to preserve Z positioning?\n").trim_end(),
            }),
            false => Value::Null,
        })
    }

    fn scene_faces(&self, args: &Value) -> Result<Value, String> {
        let stage = self.stage_of(args)?;
        let copy = whole(args, "copy")?;
        let file = stage
            .file
            .ok_or("the project is empty: it has no objects")?;
        let faces = file.model.faces(copy).map_err(|e| e.to_string())?;
        let mm = |value: f64| (value * 1e4).round() / 1e4;
        let faces: Vec<Value> = faces
            .iter()
            .map(|face| {
                json!({
                    "normal": face.normal,
                    "area": mm(face.area),
                    "drawn": face.drawn.iter().map(|p| p.map(mm)).collect::<Vec<_>>(),
                })
            })
            .collect();
        Ok(json!({ "project": stage.id, "copy": copy, "faces": faces }))
    }

    /// The flat face of a copy under the pointer ("Face under cursor"), by
    /// a line of sight in the scene: `{ face }`, null or `{ key, normal,
    /// recessed, corners }` in the object's own coordinates. The corners
    /// are left out of the face the page has already (`known`, its key).
    fn scene_face_at(&self, args: &Value) -> Result<Value, String> {
        let stage = self.stage_of(args)?;
        let copy = whole(args, "copy")?;
        let (origin, direction) = (numbers(args, "origin")?, numbers(args, "direction")?);
        let bed = stage.bed();
        let file = stage
            .file
            .ok_or("the project is empty: it has no objects")?;
        let found = (file.model)
            .face_under(bed.as_ref(), &self.around, copy, origin, direction)
            .map_err(|e| e.to_string())?;
        let face = found.map(|face| {
            let key = format!("{}-{}", face.part, face.first);
            let corners = (args["known"] != key).then_some(face.corners);
            json!({ "key": key, "normal": face.normal, "recessed": face.recessed, "corners": corners })
        });
        Ok(json!({ "project": stage.id, "copy": copy, "face": face }))
    }

    /// The face under the pointer for "Snap face to surface", by a line of
    /// sight in the scene: of what is held (`copy`, or its `part` alone)
    /// where `own`, else of everything but that and the copies `unseen`.
    /// `{ surface }`, null or `{ key, copy, part, name, point, normal,
    /// corners }` in the scene. The corners are left out of the face the
    /// page has already (`known`, its key), and where only the "point" is
    /// asked for.
    fn scene_surface_at(&self, args: &Value) -> Result<Value, String> {
        let stage = self.stage_of(args)?;
        let held = edge_engine::SnapHeld {
            copy: whole(args, "copy")?,
            part: args.get("part").and_then(Value::as_u64),
        };
        let own = args.get("own").and_then(Value::as_bool) == Some(true);
        let unseen: Vec<u64> = (args.get("unseen").and_then(Value::as_array))
            .map(|list| list.iter().filter_map(Value::as_u64).collect())
            .unwrap_or_default();
        let (origin, direction) = (numbers(args, "origin")?, numbers(args, "direction")?);
        let bed = stage.bed();
        let model = (stage.file.as_ref())
            .map(|file| &file.model)
            .ok_or("the project is empty: it has no objects")?;
        let found = model
            .surface_under(
                bed.as_ref(),
                &self.around,
                held,
                own,
                &unseen,
                origin,
                direction,
            )
            .map_err(|e| e.to_string())?;
        let surface = found.map(|found| {
            let face = &found.face;
            let key = format!("{}-{}-{}", found.copy, face.part, face.first);
            let known = args["known"] == key || args["known"] == "point";
            let object = (model.objects().iter())
                .find(|object| object.copies().iter().any(|copy| copy.id() == found.copy));
            // The object's name, with the part's where it has several.
            let name = object.map(|object| {
                let shape = object.shape();
                let part = (shape.part_ids().iter().zip(shape.parts()))
                    .find(|(id, _)| **id == face.part && shape.parts().len() > 1)
                    .and_then(|(_, part)| part.name.as_deref());
                match part {
                    Some(part) => format!("{} / {part}", object.name()),
                    None => object.name().to_owned(),
                }
            });
            json!({
                "key": key, "copy": found.copy, "part": face.part, "name": name,
                "point": found.point, "normal": face.normal,
                "corners": (!known).then_some(&face.corners),
            })
        });
        Ok(json!({ "project": stage.id, "surface": surface }))
    }

    /// Where a plane cuts a copy's object ("Cut", while the plane is
    /// placed): the lines of its section in the scene, as six numbers
    /// each, and how far the object reaches over and under the plane.
    fn cut_section(&self, args: &Value) -> Result<Value, String> {
        let stage = self.stage_of(args)?;
        let copy = whole(args, "copy")?;
        let plane = transform_of(args.get("plane").unwrap_or(&Value::Null))?;
        let bed = stage.bed();
        let file = stage
            .file
            .ok_or("the project is empty: it has no objects")?;
        let section = file
            .model
            .cut_section(bed.as_ref(), copy, &plane)
            .map_err(|e| e.to_string())?;
        // With a dovetail, whether it can be cut there.
        let groove = match cut_options(args)?.groove {
            Some(groove) => Some(
                file.model
                    .groove_meets(bed.as_ref(), copy, &plane, &groove)
                    .map_err(|e| e.to_string())?,
            ),
            None => None,
        };
        let mm = |value: f64| (value * 1e4).round() / 1e4;
        // The cut face itself, while connectors are placed on it.
        let cap = match args.get("cap").and_then(Value::as_bool) {
            Some(true) => Some(
                file.model
                    .cut_cap(bed.as_ref(), copy, &plane)
                    .map_err(|e| e.to_string())?
                    .iter()
                    .flatten()
                    .flatten()
                    .map(|value| mm(*value))
                    .collect::<Vec<f64>>(),
            ),
            _ => None,
        };
        let lines: Vec<f64> = section
            .lines
            .iter()
            .flat_map(|[a, b]| {
                a.iter()
                    .chain(b)
                    .map(|value| mm(*value))
                    .collect::<Vec<_>>()
            })
            .collect();
        Ok(json!({
            "project": stage.id,
            "copy": copy,
            "lines": lines,
            "above": mm(section.above),
            "below": mm(section.below),
            "reach": section.reach.map(|corners| corners.map(|corner| corner.map(mm))),
            "groove": groove,
            "cap": cap,
        }))
    }

    /// The face of a copy a line of sight meets ("Cut"'s "Pick face"):
    /// `{ hit: { point, normal, corners } }`, or `hit` null.
    fn cut_pick(&self, args: &Value) -> Result<Value, String> {
        let stage = self.stage_of(args)?;
        let copy = whole(args, "copy")?;
        let origin = numbers(args, "origin")?;
        let direction = numbers(args, "direction")?;
        let bed = stage.bed();
        let file = stage
            .file
            .ok_or("the project is empty: it has no objects")?;
        let hit = file
            .model
            .face_hit(bed.as_ref(), copy, origin, direction)
            .map_err(|e| e.to_string())?;
        Ok(json!({
            "project": stage.id,
            "copy": copy,
            "hit": hit.map(|hit| json!({ "point": hit.point, "normal": hit.normal, "corners": hit.corners })),
        }))
    }

    /// The pieces a cut makes of a copy's object, for a piece to be given
    /// to the other side: the model's [`edge_engine::CutPieces`].
    fn pieces_of(&self, args: &Value) -> Result<(u32, edge_engine::CutPieces), String> {
        let stage = self.stage_of(args)?;
        let copy = whole(args, "copy")?;
        let plane = transform_of(args.get("plane").unwrap_or(&Value::Null))?;
        let options = cut_options(args)?;
        let bed = stage.bed();
        let file = stage
            .file
            .ok_or("the project is empty: it has no objects")?;
        let pieces = file
            .model
            .cut_pieces(bed.as_ref(), copy, &plane, &options)
            .map_err(|e| e.to_string())?;
        Ok((stage.id, pieces))
    }

    /// `cut_parts`: how many pieces, the side each was cut on, the
    /// triangles of each (`[first, how many]` of `cut_parts_mesh`'s) and
    /// the copy's move in the scene.
    fn cut_parts(&self, args: &Value) -> Result<Value, String> {
        let (id, pieces) = self.pieces_of(args)?;
        let mut ranges: Vec<[u32; 2]> = vec![[0, 0]; pieces.upper.len()];
        for (at, piece) in pieces.piece_of.iter().enumerate() {
            let range = &mut ranges[*piece as usize];
            if range[1] == 0 {
                range[0] = at as u32;
            }
            range[1] += 1;
        }
        Ok(json!({
            "project": id,
            "count": pieces.upper.len(),
            "upper": pieces.upper,
            "ranges": ranges,
            "offset": pieces.offset,
        }))
    }

    pub(super) fn edit_bytes(&self, name: &str, args: &Value) -> Result<Vec<u8>, String> {
        match name {
            "cut_parts_mesh" => {
                let (_, pieces) = self.pieces_of(args)?;
                let object = edge_engine::SceneObject {
                    name: String::new(),
                    marks: vec![edge_engine::Mark::Filament(1); pieces.mesh.triangles.len()],
                    bounds: pieces.mesh.bounds(),
                    parts: Vec::new(),
                    vertices: pieces.mesh.vertices,
                    triangles: pieces.mesh.triangles,
                };
                Ok(super::scene::mesh_bytes(&object))
            }
            // A connector's shape at unit size, as the cut makes it, for the
            // tool to draw (`type`, `style`, `shape`, `snap` as `cut` takes
            // them).
            "cut_connector_mesh" => {
                let mut asked = args.clone();
                if let Some(object) = asked.as_object_mut() {
                    object.insert("at".into(), json!([0.0, 0.0, 0.0]));
                    object.insert("radius".into(), json!(1.0));
                    object.insert("height".into(), json!(1.0));
                    for key in ["radius_tolerance", "height_tolerance", "z_angle"] {
                        object.insert(key.into(), json!(0.0));
                    }
                }
                let c = connector_of(&asked)?;
                let snap = cut_options(&json!({ "snap": args.get("snap") }))?.snap;
                // A pin as it will be, in mm, straddling the cut
                // (`pushfit_preview_body`).
                // `hole`: a pin's hole on that side instead
                // (`render_pushfit_hole_envelopes`).
                let hole = match text(args, "hole") {
                    Some("upper") => Some(edge_engine::pushfit::PinSide::Upper),
                    Some("lower") => Some(edge_engine::pushfit::PinSide::Lower),
                    _ => None,
                };
                let mesh = if c.kind == edge_engine::ConnectorKind::Pin
                    && let Some(side) = hole
                {
                    c.pin.hole_mesh(side, 0.0)
                } else if c.kind == edge_engine::ConnectorKind::Pin {
                    c.pin.mesh(0.0, 0.0, false).mesh
                } else if c.kind == edge_engine::ConnectorKind::Flexi {
                    // The joint as it will be (`flexi_preview_body`).
                    edge_engine::flexi::preview_body(&c.flexi)
                } else if c.kind == edge_engine::ConnectorKind::Tac {
                    // The connector, or with `hole` its socket, the outline
                    // drawn round it (`update_tac_joint_models`).
                    let made = if hole.is_some() {
                        edge_engine::tac::cutter_mesh(&c.tac)
                    } else {
                        edge_engine::tac::connector_mesh(&c.tac)
                    };
                    made.unwrap_or_default()
                } else {
                    edge_engine::connector_mesh(c.kind, c.style, c.shape, snap)
                };
                let object = edge_engine::SceneObject {
                    name: String::new(),
                    marks: vec![edge_engine::Mark::Filament(1); mesh.triangles.len()],
                    bounds: mesh.bounds(),
                    parts: Vec::new(),
                    vertices: mesh.vertices,
                    triangles: mesh.triangles,
                };
                Ok(super::scene::mesh_bytes(&object))
            }
            // A side of the last curved preview (`side`: `upper`, `lower`),
            // by its number (`id`).
            "cut_preview_mesh" => {
                let previews = lock(&self.cut_preview);
                let (id, meshes) = previews.last.as_ref().ok_or("there is no preview")?;
                if args.get("id").and_then(Value::as_u64) != Some(*id) {
                    return Err("that preview has been made again".into());
                }
                let mesh = &meshes[usize::from(text(args, "side") == Some("lower"))];
                let object = edge_engine::SceneObject {
                    name: String::new(),
                    marks: vec![edge_engine::Mark::Filament(1); mesh.triangles.len()],
                    bounds: mesh.bounds(),
                    parts: Vec::new(),
                    vertices: mesh.vertices.clone(),
                    triangles: mesh.triangles.clone(),
                };
                Ok(super::scene::mesh_bytes(&object))
            }
            other => Err(format!(
                "there is no call named {other} that answers in bytes"
            )),
        }
    }

    /// Takes the last edit back, or makes the last one taken back again.
    fn step(&self, args: &Value, back: bool) -> Result<Value, String> {
        let (id, name, tool) = {
            let mut state = lock(&self.state);
            let at = state.target(args)?;
            let project = &mut state.projects[at];
            let history = &mut project.history;
            let from = if back {
                &mut history.undo
            } else {
                &mut history.redo
            };
            let step = from.pop().ok_or(if back {
                "there is nothing to undo"
            } else {
                "there is nothing to redo"
            })?;
            // What is set at the layers is not in the history, as in the
            // reference: it stays as it is (`ticks`). A step of the
            // filament list renumbers it, and takes it back with it.
            let file = match (&project.file, step.file) {
                (Some(now), Some(then)) if step.filaments.is_none() => {
                    Some(super::ticks::carried(now, &then).map_or(then, Arc::new))
                }
                (_, then) => then,
            };
            let before = std::mem::replace(&mut project.file, file);
            // The filament list's presets go back with it.
            let filaments = step.filaments.map(|choices| choices.swap_into(project));
            // And the processes of the nozzles.
            let processes = (step.processes)
                .map(|processes| super::nozzles::swap_processes(&mut state, at, processes));
            let synced = (step.synced)
                .map(|synced| Box::new(super::nozzles::swap_synced(&mut state, at, *synced)));
            let project = &mut state.projects[at];
            let counted = step.counted.map(|counted| counted.swap(project));
            let turned = step.turned.map(|turned| turned.swap(project));
            let choices = step.choices.map(|mut choices| {
                std::mem::swap(&mut project.choices, &mut *choices);
                project.forget();
                choices
            });
            let history = &mut project.history;
            let onto = if back {
                &mut history.redo
            } else {
                &mut history.undo
            };
            onto.push(Step {
                name: step.name.clone(),
                file: before.clone(),
                filaments: filaments.clone(),
                processes,
                synced,
                counted,
                choices,
                turned,
                // The tool on this side: as it was when the step was
                // last here, else as the page has it now.
                tool: step.other_tool.or_else(|| args.get("tool_state").cloned()),
                other_tool: step.tool.clone(),
            });
            history.revision += 1;
            if filaments.is_some() {
                project.forget();
            }
            settle(project, before.as_deref());
            (project.id, step.name, step.tool)
        };
        let mut more = json!({ "done": name });
        // The tool to open as it was, when the page said what it was.
        if let Some(tool) = tool {
            more["tool_state"] = tool;
        }
        self.edited(id, more)
    }
}

mod draw;

#[cfg(test)]
pub(super) mod tests;
