//! "Trace to shapes" (ImageTraceDialog.cpp, GLGizmoSVG.cpp `create_image` and
//! `edit_image_trace`): a picture's colours as parts, each an SVG drawing
//! that is raised, and the outlines of a part as a DXF file.
//!
//! What the traces and the drawings are is `edge_outline`'s. A picture is
//! read as "Image to object" reads one ([`super::image_objects`]), and the
//! two hold the last one opened together: only one of them is open.

use std::sync::Arc;

use edge_engine::emboss::{
    EmbossPart, Surface,
    svg::Drawing,
    trace::{TraceLevel, level_part},
};
use edge_engine::{Failure, Model, PartKind};
use edge_geom::{ExPolygon, Point2, UNITS_PER_MM};
use edge_outline::levels::{self, NUMBERS, RESOLUTIONS, Settings, part_name, picture_name};
use edge_outline::picture::Picture;
use edge_outline::recipe::new_group;
use edge_outline::trace::{MAX_COLOURS, Traced, trace};
use serde_json::{Value, json};

use super::{
    Session,
    emboss::{kind_name, kind_of, path_data},
    i18n::tr,
    image_objects::{REUSED, SHOWN_SIDE, filaments_of, model_of, picture_of, refused, words},
    matching::{hex, read},
    needed,
    svg::{self, nearest},
    text, whole,
};

/// The calls answered here.
pub(super) const JSON: [&str; 5] = [
    "image_trace_open",
    "image_trace_preview",
    "image_trace_make",
    "image_trace_dxf",
    "outline_dxf",
];

/// The most of a picture a project keeps (`encode_trace_source`).
const KEPT_BYTES: usize = 1536 << 10;
/// Points wider than this next to a nozzle are told of, in mm
/// (`update_info`).
const COARSE: f64 = 0.2;

fn fail(error: Failure) -> String {
    tr(&error.to_string())
}

/// The settings a call carries, within what the dialog has.
fn settings_of(args: &Value) -> Result<Settings, String> {
    (args.get("settings").and_then(Settings::from_json))
        .map(Settings::for_dialog)
        .ok_or_else(|| "the call carries no settings".into())
}

/// The filaments the person gave colours (`chosen`), those the project has.
fn chosen_of(args: &Value, count: usize) -> Vec<([u8; 3], usize)> {
    (args.get("chosen").and_then(Value::as_array))
        .into_iter()
        .flatten()
        .take(MAX_COLOURS)
        .filter_map(|one| {
            let filament = one.get("filament")?.as_u64()? as usize;
            Some((read(one.get("colour")?.as_str()?)?, filament))
        })
        .filter(|(_, filament)| (1..=count).contains(filament))
        .collect()
}

/// The filament of each level: the one given its colour, or one very close
/// to it, else the nearest; 0 where the project has none. The reference goes
/// by the level's number, which a finer trace can have for another colour.
fn filaments_for(traced: &Traced, chosen: &[([u8; 3], usize)], filaments: &[String]) -> Vec<usize> {
    let given: Vec<String> = chosen.iter().map(|(colour, _)| hex(*colour)).collect();
    (traced.levels.iter())
        .map(|level| {
            let own = nearest(level.colour, &given).filter(|near| near.1 <= REUSED);
            match own {
                Some((number, _)) => chosen[number - 1].1,
                None => nearest(level.colour, filaments).map_or(0, |(number, _)| number),
            }
        })
        .collect()
}

/// The names of the levels' layers in a DXF file (`export_dxf`).
fn layer_names(traced: &Traced, filaments: &[usize], picture: &str) -> Vec<String> {
    if let [_] = traced.levels[..] {
        return vec![picture.to_owned()];
    }
    (traced.levels.iter().zip(filaments).enumerate())
        .map(|(at, (level, filament))| {
            let colour = levels::hex(level.colour);
            // In a file for other programs, not for the person.
            match filament {
                0 => format!("Colour {} {colour}", at + 1),
                number => format!("Filament {number} {colour}"),
            }
        })
        .collect()
}

/// Writes outlines as a DXF file at `path`, which gets its ending.
fn write_dxf(path: &str, layers: &[(String, Vec<ExPolygon>)]) -> Result<Value, String> {
    let text = levels::dxf::write(layers).ok_or_else(|| tr("There is nothing to export."))?;
    let path = if path.to_ascii_lowercase().ends_with(".dxf") {
        path.to_owned()
    } else {
        format!("{path}.dxf")
    };
    std::fs::write(&path, text)
        .map_err(|error| format!("{}\n{error}", tr("Could not export the DXF file.")))?;
    Ok(json!({ "path": path }))
}

/// The settings a trace was made with, as deep as its parts are now, and the
/// filaments of its colours.
fn settings_now(trace: &[TraceLevel]) -> (Settings, Vec<Value>) {
    let mut settings = trace[0].kept.settings.clone();
    if let Some(first) = trace.iter().find(|level| level.kept.level == 0) {
        settings.depth = first.depth;
    }
    let chosen = (trace.iter())
        .map(|level| json!({ "colour": hex(level.kept.colour), "filament": level.filament }))
        .collect();
    (settings, chosen)
}

impl Session {
    pub(super) fn image_trace_json(&self, name: &str, args: &Value) -> Result<Value, String> {
        match name {
            "image_trace_open" => self.image_trace_open(args),
            "image_trace_preview" => self.image_trace_preview(args),
            "image_trace_make" => self.image_trace_make(args),
            "image_trace_dxf" => self.image_trace_dxf(args),
            "outline_dxf" => self.outline_dxf(args),
            other => Err(format!("there is no call named {other}")),
        }
    }

    /// `image_trace_open`: reads a picture (`path`, or `data` and `name`) and
    /// answers what the dialog shows of it, with the settings it starts with:
    /// those last used (`settings`), or those of the trace `part` of `object`
    /// is of, with the filaments its colours have (`chosen`). Without a file
    /// the picture is the one the project keeps; `missing` when it keeps
    /// none.
    fn image_trace_open(&self, args: &Value) -> Result<Value, String> {
        let stage = self.stage_of(args)?;
        let model = model_of(&stage);
        let edited = match args.get("object").and_then(Value::as_u64) {
            Some(object) => {
                let part = whole(args, "part")?;
                let trace = model.trace_of(object, part).map_err(fail)?;
                if trace.is_empty() {
                    return Err("that part is not of a traced picture".into());
                }
                Some((object, part, trace))
            }
            None => None,
        };
        let from_file = args.get("path").is_some() || args.get("data").is_some();
        let (picture, kept, name) = match &edited {
            Some((object, part, trace)) if !from_file => {
                let kept = model.trace_picture(*object, *part).map_err(fail)?;
                let read = kept.and_then(|kept| Some((Picture::read(&kept).ok()?, kept)));
                let Some((picture, kept)) = read else {
                    return Ok(json!({ "missing": true }));
                };
                let first = &trace[0];
                let name = picture_name(&first.name, first.kept.levels);
                (picture, Arc::new(kept), name.to_owned())
            }
            _ => picture_of(args, KEPT_BYTES)?,
        };
        let mut answer = self.hold_picture(picture, kept, name);
        let settings = match &edited {
            Some((_, part, trace)) => {
                let (settings, chosen) = settings_now(trace);
                answer["chosen"] = json!(chosen);
                let own = trace.iter().find(|level| level.id == *part);
                answer["kind"] = json!(own.map(|level| kind_name(level.kind)));
                settings
            }
            None => (args.get("settings").and_then(Settings::from_json)).unwrap_or_default(),
        };
        answer["settings"] = settings.for_dialog().json();
        answer["limits"] = json!(NUMBERS);
        answer["resolutions"] = json!(RESOLUTIONS);
        Ok(answer)
    }

    /// `image_trace_preview`: what the settings come to, traced coarser than
    /// it is made: each level's outline in the picture's place, its colour,
    /// filament and depth, the size of it all, and what there is to say.
    /// `error` where nothing is found.
    fn image_trace_preview(&self, args: &Value) -> Result<Value, String> {
        let source = self.source_shown(args)?;
        let settings = settings_of(args)?;
        let model = model_of(&self.stage_of(args)?);
        let filaments = filaments_of(&model);
        let mut params = settings.trace.clone();
        params.max_side = params.max_side.min(SHOWN_SIDE);
        let traced = match trace(&source.shown, &params) {
            Ok(traced) => traced,
            Err(error) => {
                return Ok(json!({ "error": refused(error), "filaments": filaments }));
            }
        };
        let own = filaments_for(&traced, &chosen_of(args, filaments.len()), &filaments);
        let rings =
            || (traced.levels.iter()).flat_map(|l| l.shape.iter().flat_map(ExPolygon::rings));
        // As it is made, of the whole picture.
        let longest = source.picture.width().max(source.picture.height());
        let points = longest.min(settings.trace.max_side) as f64;
        let point = traced.width.max(traced.height) / points;
        let mut warnings: Vec<String> = traced.warnings.iter().map(words).collect();
        if point > COARSE {
            warnings.push(tr(
                "Pixels are large compared to a nozzle, raise the resolution for finer details.",
            ));
        }
        let layers: Vec<Value> = (levels::dxf_layers(&traced, &[]).iter())
            .zip(&traced.levels)
            .zip(&own)
            .enumerate()
            .map(|(at, (((_, shape), level), filament))| {
                json!({
                    "d": path_data(shape, 1.0 / UNITS_PER_MM).0,
                    "colour": hex(level.colour),
                    "filament": filament,
                    "depth": settings.depth_of(at),
                })
            })
            .collect();
        Ok(json!({
            "layers": layers,
            // The picture's, its bottom left corner at the origin.
            "box": [0.0, -traced.height, traced.width, traced.height],
            "width": traced.width,
            "height": traced.height,
            "threshold": traced.threshold,
            "from_alpha": traced.from_alpha,
            "found": traced.colours_found,
            "point": point,
            "outlines": rings().count(),
            "points": rings().map(|ring| ring.points.len()).sum::<usize>(),
            "warnings": warnings,
            "filaments": filaments,
        }))
    }

    /// `image_trace_make`, one step of the history: adds the levels as parts
    /// of `kind` where a drawing dropped there would go
    /// ([`Session::svg_add`](super::svg)), each off the surface unless
    /// `use_surface` is false; or with `edit` (an object and a part) puts
    /// them in the place of those of that part's trace. Answers as an edit
    /// does, with the settings for the next time.
    fn image_trace_make(&self, args: &Value) -> Result<Value, String> {
        let source = self.source_shown(args)?;
        let settings = settings_of(args)?;
        let stage = self.stage_of(args)?;
        let mut model = model_of(&stage);
        let filaments = filaments_of(&model);
        let traced = trace(&source.picture, &settings.trace).map_err(refused)?;
        let own = filaments_for(&traced, &chosen_of(args, filaments.len()), &filaments);
        let name = match source.name.as_str() {
            "" => tr("Image"),
            name => name.to_owned(),
        };
        let raised = |levels: &[levels::LevelPart],
                      group: &str,
                      kinds: &[PartKind],
                      surface: &dyn Fn([f64; 2]) -> Result<Option<Arc<Surface>>, String>|
         -> Result<Vec<EmbossPart>, String> {
            (levels.iter().zip(kinds).enumerate())
                .map(|(at, (level, kind))| {
                    let filament = matches!(kind, PartKind::Normal | PartKind::Modifier)
                        .then_some(own[at])
                        .filter(|number| *number > 0);
                    level_part(
                        level,
                        (group, at),
                        part_name(&name, at, levels.len()),
                        *kind,
                        surface(level.offset)?.as_deref(),
                        filament,
                    )
                    .map_err(fail)
                })
                .collect()
        };
        let edited = match args.get("edit").filter(|edit| !edit.is_null()) {
            Some(edit) => {
                let (object, part) = (whole(edit, "object")?, whole(edit, "part")?);
                let trace = model.trace_of(object, part).map_err(fail)?;
                let own = (trace.iter().find(|level| level.id == part).cloned())
                    .ok_or("that part is not of a traced picture")?;
                Some((object, own))
            }
            None => None,
        };
        let mut answer = if let Some((object, old)) = edited {
            let group = old.kept.group.clone();
            let levels = levels::parts(&traced, &settings, &group, &source.kept);
            let seats = (model.trace_seats(object, old.id, levels.len())).map_err(fail)?;
            let kinds: Vec<PartKind> = seats.iter().map(|(_, kind)| *kind).collect();
            let shared = old.shared_frame();
            let parts = raised(&levels, &group, &kinds, &|offset| {
                if !old.use_surface {
                    return Ok(None);
                }
                let frame = EmbossPart::place(offset).then(&shared);
                self.text_surface(&model, object, Some(old.id), &frame)
            })?;
            let made = model
                .set_trace(stage.bed().as_ref(), object, old.id, parts)
                .map_err(fail)?;
            self.embossed(
                &stage,
                model,
                "Edit image trace",
                false,
                made.first().copied(),
                None,
            )?
        } else {
            let kind = kind_of(text(args, "kind"))?;
            let place = self.place_of(&stage, &mut model, args)?;
            let step = place.step();
            let group = new_group();
            let levels = levels::parts(&traced, &settings, &group, &source.kept);
            let flat = args.get("use_surface") == Some(&json!(false));
            let parts = raised(&levels, &group, &vec![kind; levels.len()], &|offset| {
                if flat {
                    return Ok(None);
                }
                self.followed(&model, &place, offset)
            })?;
            let (part, copy) = svg::put(&stage, &mut model, place, kind, name.clone(), parts)?;
            self.embossed(&stage, model, step, false, part, copy)?
        };
        answer["settings"] = settings.json();
        Ok(answer)
    }

    /// `image_trace_dxf`: the levels' outlines, traced as they are made, as a
    /// DXF file at `path`.
    fn image_trace_dxf(&self, args: &Value) -> Result<Value, String> {
        let source = self.source_shown(args)?;
        let settings = settings_of(args)?;
        let filaments = filaments_of(&model_of(&self.stage_of(args)?));
        let traced = trace(&source.picture, &settings.trace).map_err(refused)?;
        let own = filaments_for(&traced, &chosen_of(args, filaments.len()), &filaments);
        let names = layer_names(&traced, &own, &source.name);
        write_dxf(needed(args, "path")?, &levels::dxf_layers(&traced, &names))
    }

    /// `outline_dxf`: the outline of a part made of a text or a drawing, as
    /// large as copy `copy` shows it, as a DXF file at `path`; without one,
    /// what such a file is called (`suggested`).
    fn outline_dxf(&self, args: &Value) -> Result<Value, String> {
        let stage = self.stage_of(args)?;
        let (object, part) = (whole(args, "object")?, whole(args, "part")?);
        let model: &Model = &stage.file.as_ref().ok_or("the project has no model")?.model;
        let held = (model.objects().iter().find(|held| held.id() == object))
            .ok_or("there is no such object")?;
        let at = (held.shape().part_ids().iter())
            .position(|id| *id == part)
            .ok_or("there is no such part")?;
        let own = held.shape().parts()[at].name.clone().unwrap_or_default();
        let Some(path) = text(args, "path") else {
            let name = match own.as_str() {
                "" => held.name().to_owned(),
                own if own == held.name() => own.to_owned(),
                own => format!("{} - {own}", held.name()),
            };
            // No sign in it that some system has no file names with.
            let name: String = (name.chars())
                .map(|c| {
                    if c.is_control() || "<>:\"/\\|?*".contains(c) {
                        '_'
                    } else {
                        c
                    }
                })
                .collect();
            return Ok(json!({ "suggested": format!("{name}.dxf") }));
        };
        let none = || tr("This part has no outline to export.");
        let (mut shape, unit) = if let Some(volume) = model.text_of(object, part).map_err(fail)? {
            self.outline_of_text(&volume)?
        } else {
            let svg = model.svg_of(object, part).map_err(fail)?.ok_or_else(none)?;
            let drawn = (Drawing::read(svg.data.clone()).and_then(|drawing| drawing.shape(1.0)))
                .map_err(|error| error.to_string())?;
            (drawn.regions().to_vec(), svg.shape.scale)
        };
        if shape.is_empty() {
            return Err(none());
        }
        let frame = model.emboss_frame(object, part).map_err(fail)?;
        let copy = match args.get("copy").and_then(Value::as_u64) {
            Some(copy) => copy,
            None => held.copies().first().ok_or("the object has no copy")?.id(),
        };
        let [wide, high, _] =
            (model.emboss_scale(stage.bed().as_ref(), copy, &frame)).map_err(fail)?;
        let [mut x, y] = [wide, high].map(|scale| scale * unit * UNITS_PER_MM);
        // Mirrored as it is shown, which the reference does not look at.
        let (scene, _) =
            (model.in_scene(stage.bed().as_ref(), copy)).ok_or("the object has no such copy")?;
        let mirrored = frame.then(&scene).determinant() < 0.0;
        if mirrored {
            x = -x;
        }
        for region in &mut shape {
            for ring in std::iter::once(&mut region.contour).chain(&mut region.holes) {
                for p in &mut ring.points {
                    *p = Point2 {
                        x: (p.x as f64 * x).round() as i64,
                        y: (p.y as f64 * y).round() as i64,
                    };
                }
                if mirrored {
                    ring.points.reverse();
                }
            }
        }
        let layer = if own.is_empty() {
            "Outline".to_owned()
        } else {
            own
        };
        write_dxf(path, &[(layer, shape)])
    }
}

#[cfg(test)]
mod tests;
