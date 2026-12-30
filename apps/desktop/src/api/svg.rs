//! The SVG tool (Gizmos/GLGizmoSVG.cpp): drawings made into parts, and the
//! edits of a part made of one (`edge_engine::emboss::svg`).
//!
//! A drawing comes from a file on this computer the person picks or drops,
//! or, from a page that is given no paths (a file dropped on a browser), as
//! its text. It is untrusted: it is read as shapes and nothing in it is run
//! or fetched (`edge_svg`). The page is given the outline of what it makes,
//! never the file itself.
//!
//! A turn, a move or a mirroring of a flat drawing leaves its mesh as it is,
//! with what is painted on it; what changes its shape makes it again.

use std::{
    io::Read as _,
    path::Path,
    sync::{Arc, Mutex},
};

use edge_engine::{
    Failure, Model, PartKind, Transform,
    emboss::{
        self, EmbossPart, Surface,
        svg::{Drawing, DrawnShape, SimpleShape, SvgError, Unsupported, Warning, stem},
        trace::TraceLevel,
    },
};
use serde_json::{Value, json};

use super::{
    Session,
    emboss::{kind_name, kind_of, move_along_z, path_data, text_keep_up, three},
    i18n::{fill, tr},
    lock, needed, text, whole,
};

/// The calls answered here.
pub(super) const JSON: [&str; 6] = [
    "svg_part",
    "svg_edit",
    "svg_save_as",
    "svg_paths",
    "svg_split",
    "svg_shape",
];

/// UntrustedInput.hpp `SVG_MAX_FILE_BYTES`.
const MAX_BYTES: u64 = 8 << 20;

/// This app's own words: the reference says "text projection" of a drawing
/// too (EmbossJob.cpp `cut_surface`).
const NO_SURFACE: &str = "There is no valid surface under the drawing to project it onto.";

/// The most of an outline the page is sent to show.
const MAX_SHOWN: usize = 20_000;

/// The scale a part's side may come to: what the reference's size boxes
/// take (`minimal_scale_ratio_change`, a metre and more).
const SIZE: std::ops::RangeInclusive<f64> = 0.01..=1e4;

/// The last drawing read and the last shape made of it, for the changes
/// that keep it.
#[derive(Default)]
pub(super) struct Last(Mutex<Option<(Arc<Drawing>, f64, DrawnShape)>>);

/// A drawing's file and where it is from.
struct Source {
    data: Arc<Vec<u8>>,
    /// Where it is on this computer, or its name alone.
    path: Option<String>,
}

fn fail(error: Failure) -> String {
    let text = error.to_string();
    if text.starts_with(emboss::NO_SURFACE) {
        return NO_SURFACE.into();
    }
    tr(&text)
}

/// GLGizmoSVG.cpp `init_image`, `select_shape`, `choose_svg_file`.
fn refused(error: &SvgError, name: &str) -> String {
    match error {
        SvgError::TooLarge => fill(
            &tr("SVG file is too large to be loaded (limit %1% MB) (%2%)."),
            &[&(MAX_BYTES >> 20), &name],
        ),
        SvgError::NotSvg => fill(&tr("Nano SVG parser can't load from file (%1%)."), &[&name]),
        _ => fill(
            &tr(
                "SVG file is too complex to be loaded, it has too many shapes or points (%1%). Simplify it in a vector editor and try again.",
            ),
            &[&name],
        ),
    }
}

/// Reads the file at `path`, when it is an SVG's by its name and size.
fn read_file(path: &str) -> Result<Source, String> {
    let is_svg = Path::new(path)
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("svg"));
    if !is_svg {
        return Err(fill(
            &tr("Filename has to end with \".svg\" but you selected %1%"),
            &[&path],
        ));
    }
    let gone = || fill(&tr("File does NOT exist (%1%)."), &[&path]);
    if !Path::new(path).is_file() {
        return Err(gone());
    }
    let mut data = Vec::new();
    std::fs::File::open(path)
        .and_then(|file| file.take(MAX_BYTES + 1).read_to_end(&mut data))
        .map_err(|_| gone())?;
    if data.len() as u64 > MAX_BYTES {
        return Err(refused(&SvgError::TooLarge, path));
    }
    Ok(Source {
        data: Arc::new(data),
        path: Some(path.to_owned()),
    })
}

/// The drawing a call names: `path`, or its text (`data`) and `name`.
fn source_of(args: &Value) -> Result<Source, String> {
    if let Some(data) = text(args, "data") {
        return Ok(Source {
            data: Arc::new(data.as_bytes().to_vec()),
            path: text(args, "name").map(str::to_owned),
        });
    }
    read_file(needed(args, "path")?)
}

/// The words for what of a drawing is not made as it is drawn.
fn words(warnings: &[Warning]) -> Vec<String> {
    let listed = |unsupported: &[Unsupported]| {
        let words: Vec<String> = unsupported
            .iter()
            .map(|one| match one {
                Unsupported::Opacity(by) => fill(&tr("Opacity (%1%)"), &[&format!("{by:.2}")]),
                Unsupported::Gradient(name) => fill(&tr("Color gradient (%1%)"), &[name]),
                Unsupported::OpenPath => tr("Open filled path"),
            })
            .collect();
        words.join(", ")
    };
    let mut said: Vec<String> = Vec::new();
    for warning in warnings {
        let line = match warning {
            Warning::NotHealed => {
                tr("Path can't be healed from self-intersection and multiple points.")
            }
            Warning::FinalNotHealed => tr(
                "Final shape contains self-intersection or multiple points with same coordinate.",
            ),
            Warning::Invisible(id) => fill(&tr("Shape is marked as invisible (%1%)."), &[id]),
            Warning::Fill(id, what) => fill(
                &tr("Fill of shape (%1%) contains unsupported: %2%."),
                &[id, &listed(what)],
            ),
            Warning::Stroke(id, what) => fill(
                &tr("Stroke of shape (%1%) contains unsupported: %2%."),
                &[id, &listed(what)],
            ),
            Warning::ThinStroke(id, least) => fill(
                &tr("Stroke of shape (%1%) is too thin (minimal width is %2% mm)."),
                &[id, least],
            ),
        };
        if !said.contains(&line) {
            said.push(line);
        }
        // A drawing of ten thousand faults is told by its first.
        if said.len() == 20 {
            said.push("…".into());
            break;
        }
    }
    said
}

fn scaled(x: f64, y: f64) -> Transform {
    let mut out = Transform::IDENTITY;
    out.rows[0][0] = x;
    out.rows[1][1] = y;
    out
}

fn number(args: &Value, key: &str) -> Option<f64> {
    args.get(key)
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite())
}

mod add;
pub(super) use add::{nearest, put};

impl Session {
    pub(super) fn svg_json(&self, name: &str, args: &Value) -> Result<Value, String> {
        match name {
            "svg_part" => self.svg_part(args),
            "svg_edit" => self.svg_edit(args),
            "svg_save_as" => self.svg_save_as(args),
            "svg_paths" => self.svg_paths(args),
            "svg_split" => self.svg_split(args),
            "svg_shape" => self.svg_shape(args),
            other => Err(format!("there is no call named {other}")),
        }
    }

    /// The shape of a file's drawing for a part scaled by `scale`, in words
    /// when there is none.
    fn drawn(&self, source: &Source, scale: f64) -> Result<DrawnShape, String> {
        let name = source.path.as_deref().unwrap_or("svg");
        let held = lock(&self.svg.0)
            .as_ref()
            .filter(|(drawing, ..)| {
                Arc::ptr_eq(&drawing.data, &source.data) || drawing.data == source.data
            })
            .cloned();
        let drawing = match held {
            Some((_, at, shape)) if at == scale => return Ok(shape),
            Some((drawing, ..)) => drawing,
            None => Arc::new(Drawing::read(source.data.clone()).map_err(|e| refused(&e, name))?),
        };
        let shape = drawing.shape(scale).map_err(|e| refused(&e, name))?;
        if shape.is_empty() {
            return Err(fill(
                &tr("SVG file does NOT contain a single path to be embossed (%1%)."),
                &[&name],
            ));
        }
        *lock(&self.svg.0) = Some((drawing, scale, shape.clone()));
        Ok(shape)
    }

    /// `svg_part`: what a part made of a drawing is, for the panel: its
    /// file, its outline, its size and depth in the scene, its kind, its
    /// turn (clockwise, in degrees) and its distance from the surface, and
    /// what of the drawing is not made as it is drawn.
    fn svg_part(&self, args: &Value) -> Result<Value, String> {
        let stage = self.stage_of(args)?;
        let bed = stage.bed();
        let file = stage.file.as_ref().ok_or("the project has no model")?;
        let (object, part) = (whole(args, "object")?, whole(args, "part")?);
        let model = &file.model;
        let svg = model
            .svg_of(object, part)
            .map_err(fail)?
            .ok_or("that part is not an SVG drawing")?;
        let held = (model.objects().iter())
            .find(|held| held.id() == object)
            .ok_or("there is no such object")?;
        let at = (held.shape().part_ids().iter())
            .position(|id| *id == part)
            .ok_or("there is no such part")?;
        let copy = match args.get("copy").and_then(Value::as_u64) {
            Some(copy) => copy,
            None => held.copies().first().ok_or("the object has no copy")?.id(),
        };
        let frame = model.emboss_frame(object, part).map_err(fail)?;
        let scale = model
            .emboss_scale(bed.as_ref(), copy, &frame)
            .map_err(fail)?;
        let path = svg.shape.svg_path.clone();
        let source = Source {
            data: svg.data.clone(),
            path: path.clone().or(svg.shape.svg_path_in_3mf.clone()),
        };
        // What was made without a file, or of a piece of one, goes by the
        // part's name: its entry's in the project says nothing to a person.
        let shape = SimpleShape::read(&svg.data).map(|shape| add::told(&shape));
        let trace = model.trace_of(object, part).map_err(fail)?;
        let level = trace.iter().find(|level| level.id == part);
        let made = shape.is_some()
            || level.is_some()
            || add::is_piece(svg.shape.svg_path_in_3mf.as_deref());
        let name = if path.is_none() && made {
            add::part_of(model, object, part)?.1
        } else {
            source.path.as_deref().map(stem).unwrap_or_default()
        };
        // A drawing that can be read no more is still told of, with why.
        let (size, picture, warnings) = match self.drawn(&source, scale[0].max(scale[1])) {
            Ok(shape) => {
                let [width, height] = shape.size();
                let (d, view) = path_data(shape.regions(), 1e-6);
                (
                    Some([width * scale[0], height * scale[1]]),
                    (d.len() <= MAX_SHOWN * 12).then(|| json!({ "d": d, "box": view })),
                    words(&shape.warnings),
                )
            }
            Err(why) => (None, None, vec![why]),
        };
        let distance = model
            .emboss_distance(bed.as_ref(), object, part, copy)
            .ok()
            .flatten();
        let angle = model
            .emboss_angle(bed.as_ref(), copy, &frame)
            .map_err(fail)?;
        Ok(json!({
            "object": object,
            "part": part,
            "name": name,
            // Whether it never had a file of its own.
            "made": path.is_none() && made,
            // Of a simple shape, what it was made of.
            "shape": shape,
            // Of a traced picture, which of its colours, from 1, of how many.
            "trace": level.map(|level| [level.kept.level + 1, level.kept.levels]),
            "own_depth": svg.shape.depth,
            "filament": held.shape().parts()[at].own_filament.unwrap_or(0),
            "path": path,
            "on_disk": path.as_deref().is_some_and(|path| Path::new(path).is_file()),
            "picture": picture,
            "size": size,
            // Whether its width and height are drawn at one scale.
            "even": (scale[0] / scale[1] - 1.0).abs() < 1e-4,
            "scaled": scale[..2].iter().any(|s| (s - 1.0).abs() > 1e-4),
            "depth": svg.shape.depth * scale[2],
            "use_surface": svg.shape.use_surface,
            "kind": kind_name(held.shape().parts()[at].kind),
            "only_part": model.is_only_printed_part(object, part).map_err(fail)?,
            // Whether there is something it could follow the surface of.
            "ground": model.has_ground(object, part).map_err(fail)?,
            "angle": -angle.to_degrees(),
            "distance": distance,
            "warnings": warnings,
        }))
    }

    /// `svg_edit`, one step of the history: `op` "add" makes parts (or,
    /// with no object, an object) of a drawing or a simple shape; "set"
    /// changes one as asked; "shape" makes a simple shape another one;
    /// "bake" makes it a mesh like any other; "forget" lets go of its
    /// file's path. With `merge`, a change of the same kind as the last is
    /// one step with it, as a slider drawn along.
    fn svg_edit(&self, args: &Value) -> Result<Value, String> {
        let stage = self.stage_of(args)?;
        let bed = stage.bed();
        let mut model = match &stage.file {
            Some(file) => file.model.clone(),
            None => Model::new(),
        };
        let merge = args.get("merge").and_then(Value::as_bool) == Some(true);
        let ids = || Ok::<_, String>((whole(args, "object")?, whole(args, "part")?));
        let (name, part, made) = match needed(args, "op")? {
            "add" => self.svg_add(&stage, &mut model, args)?,
            "set" => {
                let (object, part) = ids()?;
                let name = self.svg_set(&stage, &mut model, object, part, args)?;
                (name, Some(part), None)
            }
            "shape" => {
                let (object, part) = ids()?;
                let name = self.svg_reshape(&stage, &mut model, object, part, args)?;
                (name, Some(part), None)
            }
            "bake" => {
                let (object, part) = ids()?;
                model
                    .bake_emboss(bed.as_ref(), object, part)
                    .map_err(fail)?;
                ("Bake SVG", Some(part), None)
            }
            "forget" => {
                let (object, part) = ids()?;
                model
                    .set_svg_path(bed.as_ref(), object, part, None)
                    .map_err(fail)?;
                ("Forget the file path", Some(part), None)
            }
            // Of every drawing that is not in the project's file yet.
            "forget_all" => {
                for (object, part) in paths_of(&model) {
                    model
                        .set_svg_path(bed.as_ref(), object, part, None)
                        .map_err(fail)?;
                }
                ("Forget the file path", None, None)
            }
            other => return Err(format!("there is no SVG edit {other}")),
        };
        self.embossed(&stage, model, name, merge, part, made)
    }

    /// Changes a drawing's part in what the call names, and leaves the rest:
    /// `file` ("reload", or a file as `source_of` reads one), `size` (width
    /// and height in the scene), `depth` (in the scene), `use_surface`,
    /// `angle` (clockwise, in degrees), `distance`, `mirror` ("x", "y"),
    /// `face_camera` and `kind`. Answers the step's name.
    fn svg_set(
        &self,
        stage: &super::scene::Stage,
        model: &mut Model,
        object: u64,
        part: u64,
        args: &Value,
    ) -> Result<&'static str, String> {
        let bed = stage.bed();
        let copy = whole(args, "copy")?;
        let was = model
            .svg_of(object, part)
            .map_err(fail)?
            .ok_or("that part is not an SVG drawing")?;
        // The other colours of a traced picture go where it goes.
        let mut beside = model.trace_of(object, part).map_err(fail)?;
        beside.retain(|level| level.id != part);
        let mut name = "SVG change";
        let mut remake = false;
        // The file.
        let mut in_3mf = was.shape.svg_path_in_3mf.clone();
        let mut source = Source {
            data: was.data.clone(),
            path: was.shape.svg_path.clone(),
        };
        if let Some(file) = args.get("file").filter(|file| !file.is_null()) {
            source = match file.as_str() {
                Some("reload") => {
                    let path = source.path.as_deref();
                    let gone = || fill(&tr("File does NOT exist (%1%)."), &[&""]);
                    read_file(path.ok_or_else(gone)?)?
                }
                _ => {
                    in_3mf = None;
                    source_of(file)?
                }
            };
            remake = true;
        }
        let mut frame = model.emboss_frame(object, part).map_err(fail)?;
        let scale_of = |model: &Model, frame: &Transform| {
            model.emboss_scale(bed.as_ref(), copy, frame).map_err(fail)
        };
        let mut scale = scale_of(model, &frame)?;
        let depth = match number(args, "depth") {
            Some(depth) => {
                remake = true;
                // `limits.depth`.
                depth.clamp(0.01, 1e4) / scale[2]
            }
            None => was.shape.depth,
        };
        if let Some(size) = args.get("size").and_then(Value::as_array) {
            let now = self.drawn(&source, scale[0].max(scale[1]))?.size();
            let mut by = [1.0; 2];
            for (axis, by) in by.iter_mut().enumerate() {
                let wanted = size.get(axis).and_then(Value::as_f64).unwrap_or(0.0);
                let had = now[axis] * scale[axis];
                if !SIZE.contains(&wanted) {
                    return Err(format!("a drawing cannot be made {wanted} mm large"));
                }
                // A drawing of a line has no height to scale.
                if had > 1e-6 {
                    *by = wanted / had;
                }
            }
            frame = scaled(by[0], by[1]).then(&frame);
            remake = true;
        }
        // "Reset scale": as large as it is drawn, in the scene.
        if args.get("reset_scale").and_then(Value::as_bool) == Some(true) {
            frame = scaled(1.0 / scale[0], 1.0 / scale[1]).then(&frame);
            remake = true;
        }
        match text(args, "mirror") {
            Some("x") => frame = scaled(-1.0, 1.0).then(&frame),
            Some("y") => frame = scaled(1.0, -1.0).then(&frame),
            Some(other) => return Err(format!("there is no mirroring {other}")),
            None => {}
        }
        if text(args, "mirror").is_some() {
            name = "Set Mirror";
        }
        if let Some(degrees) = number(args, "angle") {
            let now = model
                .emboss_angle(bed.as_ref(), copy, &frame)
                .map_err(fail)?;
            frame = model
                .emboss_turned(bed.as_ref(), copy, &frame, -degrees.to_radians() - now)
                .map_err(fail)?;
            name = "SVG rotate";
        }
        let only = model.is_only_printed_part(object, part).map_err(fail)?;
        let use_surface = args
            .get("use_surface")
            .and_then(Value::as_bool)
            .unwrap_or(was.shape.use_surface)
            && !only;
        if let Some(wanted) = number(args, "distance")
            && !use_surface
        {
            let now = model
                .emboss_distance(bed.as_ref(), object, part, copy)
                .map_err(fail)?
                .unwrap_or(0.0);
            // In the scene, whatever the frame is scaled by.
            frame = move_along_z(&frame, (wanted - now) * length(&frame) / scale[2]);
            name = "SVG move";
        }
        if let Some(camera) = args.get("face_camera").filter(|v| !v.is_null()) {
            let eye = (camera.get("eye"))
                .map(|_| three(camera, "eye"))
                .transpose()?;
            let forward = three(camera, "forward")?;
            frame = model
                .emboss_facing(
                    bed.as_ref(),
                    object,
                    copy,
                    &frame,
                    eye,
                    forward,
                    text_keep_up(args),
                )
                .map_err(fail)?;
            name = "SVG rotate";
        }
        let kind = match args.get("kind") {
            Some(_) => Some(kind_of(text(args, "kind"))?),
            None => None,
        };
        // What follows a surface is cut from it anew wherever it goes.
        remake |= kind.is_some() || use_surface || use_surface != was.shape.use_surface;
        if frame.rows.iter().flatten().any(|v| !v.is_finite()) || frame.determinant() == 0.0 {
            return Err("the drawing would be squashed flat".into());
        }
        if !remake {
            model
                .move_emboss(bed.as_ref(), object, part, &frame)
                .map_err(fail)?;
            self.bring_levels(stage, model, object, part, &beside)?;
            return Ok(name);
        }
        if use_surface
            && !was.shape.use_surface
            && let Some(offset) = model
                .emboss_surface_offset(object, part, &frame)
                .map_err(fail)?
        {
            frame = emboss::moved_in_frame(&frame, offset);
        }
        let surface = if use_surface {
            Some(
                self.text_surface(model, object, Some(part), &frame)?
                    .ok_or(NO_SURFACE)?,
            )
        } else {
            None
        };
        let (now, called) = add::part_of(model, object, part)?;
        let now = kind.unwrap_or(now);
        // It keeps a name that is not its old file's (`process`).
        let old = (was.shape.svg_path.as_deref()).or(was.shape.svg_path_in_3mf.as_deref());
        let named =
            args.get("file").is_none_or(Value::is_null) || old.map(stem) != Some(called.clone());
        scale = scale_of(model, &frame)?;
        let shape = self.drawn(&source, scale[0].max(scale[1]))?;
        let mut made = shape
            .raise(depth, now, surface.as_deref(), source.path, in_3mf)
            .map_err(fail)?;
        if named && !called.is_empty() {
            made.name = called;
        }
        model
            .set_emboss(bed.as_ref(), object, part, made, Some(frame), kind)
            .map_err(fail)?;
        self.bring_levels(stage, model, object, part, &beside)?;
        Ok(name)
    }

    /// Stands the levels `beside` a changed one of the same trace where its
    /// frame has them, on the surface when it is (`sync_image_trace_group`).
    fn bring_levels(
        &self,
        stage: &super::scene::Stage,
        model: &mut Model,
        object: u64,
        part: u64,
        beside: &[TraceLevel],
    ) -> Result<(), String> {
        let bed = stage.bed();
        // With another file it is of the trace no more.
        let now = model.trace_of(object, part).map_err(fail)?;
        let Some(moved) = now.iter().find(|level| level.id == part) else {
            return Ok(());
        };
        for level in beside {
            if level.kept.group != moved.kept.group {
                continue;
            }
            let frame = EmbossPart::place(level.kept.offset).then(&moved.shared_frame());
            if !moved.use_surface && !level.use_surface {
                if !same_place(&frame, &level.frame) {
                    model
                        .move_emboss(bed.as_ref(), object, level.id, &frame)
                        .map_err(fail)?;
                }
                continue;
            }
            if moved.use_surface && level.use_surface && same_place(&frame, &level.frame) {
                continue;
            }
            let was = (model.svg_of(object, level.id).map_err(fail)?)
                .ok_or("that part is not an SVG drawing")?;
            let surface = if moved.use_surface {
                self.text_surface(model, object, Some(level.id), &frame)?
            } else {
                None
            };
            let shape = (Drawing::read(was.data.clone()).and_then(|drawing| drawing.shape(1.0)))
                .map_err(|error| refused(&error, &level.name))?;
            let raise = |on: Option<&Surface>| {
                let entry = was.shape.svg_path_in_3mf.clone();
                shape.raise(level.depth, level.kind, on, None, entry)
            };
            // One that reaches past the surface stays flat, as when added.
            let followed = surface.as_deref().and_then(|on| raise(Some(on)).ok());
            let mut made = match followed {
                Some(made) => made,
                None => raise(None).map_err(fail)?,
            };
            made.name = level.name.clone();
            model
                .set_emboss(bed.as_ref(), object, level.id, made, Some(frame), None)
                .map_err(fail)?;
        }
        Ok(())
    }

    /// `svg_save_as`: writes a part's drawing to `path`, which is its file
    /// from then on ("Save as").
    fn svg_save_as(&self, args: &Value) -> Result<Value, String> {
        let stage = self.stage_of(args)?;
        let (object, part) = (whole(args, "object")?, whole(args, "part")?);
        let path = needed(args, "path")?;
        let path = if path.to_ascii_lowercase().ends_with(".svg") {
            path.to_owned()
        } else {
            format!("{path}.svg")
        };
        let file = stage.file.as_ref().ok_or("the project has no model")?;
        let mut model = file.model.clone();
        let svg = model
            .svg_of(object, part)
            .map_err(fail)?
            .ok_or("that part is not an SVG drawing")?;
        std::fs::write(&path, svg.data.as_slice()).map_err(|e| format!("{path}: {e}"))?;
        model
            .set_svg_path(stage.bed().as_ref(), object, part, Some(path))
            .map_err(fail)?;
        self.embossed(&stage, model, "Change file", false, Some(part), None)
    }

    /// `svg_paths`: the parts whose drawing's place on this computer would
    /// go into the project's file for the first time, for the question
    /// before it is saved (Plater.cpp, "Private protection").
    fn svg_paths(&self, args: &Value) -> Result<Value, String> {
        let stage = self.stage_of(args)?;
        let parts: Vec<u64> = (stage.file.as_ref())
            .map(|file| paths_of(&file.model))
            .unwrap_or_default()
            .into_iter()
            .map(|(_, part)| part)
            .collect();
        Ok(json!({ "parts": parts }))
    }
}

/// Whether two frames are the same but for rounding.
fn same_place(a: &Transform, b: &Transform) -> bool {
    let both = a.rows.iter().flatten().zip(b.rows.iter().flatten());
    both.into_iter().all(|(a, b)| (a - b).abs() < 1e-7)
}

/// How long the frame's own Z is.
fn length(frame: &Transform) -> f64 {
    frame.rows[2].iter().map(|v| v * v).sum::<f64>().sqrt()
}

/// The parts, with their objects, whose drawing has a folder in its path
/// and no entry in a project yet.
fn paths_of(model: &Model) -> Vec<(u64, u64)> {
    let mut found = Vec::new();
    for object in model.objects() {
        for (part, id) in object.shape().parts().iter().zip(object.shape().part_ids()) {
            let Some(svg) = &part.svg else { continue };
            let placed =
                (svg.shape.svg_path.as_deref()).is_some_and(|path| path.contains(['/', '\\']));
            if placed && svg.shape.svg_path_in_3mf.is_none() {
                found.push((object.id(), *id));
            }
        }
    }
    found
}

#[cfg(test)]
mod tests;
