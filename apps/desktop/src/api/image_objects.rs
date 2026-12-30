//! "Image to object...": a cookie cutter, a box with a lid or a clicker made
//! from the outline of a picture, and "Edit image object..."
//! (ImageToObjectDialog.cpp). The shapes and meshes are `edge_outline`'s;
//! here is what the dialog asks for as it is drawn and what it adds.
//!
//! The picture is a file from anywhere: how large it is is looked at before
//! it is read and before it is decoded, and of it only a small copy of its
//! points goes into the project. The session holds the last one opened, so
//! that a setting changed does not send it again.

use std::io::Read as _;
use std::path::Path;
use std::sync::{Arc, Mutex};

use edge_engine::{ImageObject, ImageObjectPart, ImageRecipe, Model};
use edge_geom::ExPolygon;
use edge_outline::picture::{MAX_BYTES, Picture};
use edge_outline::recipe::{Kind, Settings, match_colours, new_group};
use edge_outline::silhouette::Silhouette;
use edge_outline::trace::{self, MAX_COLOURS, trace};
use edge_outline::{Object, OutlineError, Said, boxes, clicker, cutter};
use serde_json::{Value, json};

use super::{
    Session,
    emboss::path_data,
    i18n::{fill, tr},
    lock,
    matching::{hex, read},
    needed,
    scene::Stage,
    svg::nearest,
    text, whole,
};
use crate::hosts::from_base64;

/// The calls answered here.
pub(super) const JSON: [&str; 4] = [
    "image_object_open",
    "image_object_preview",
    "image_object_match",
    "image_object_make",
];
pub(super) const BYTES: [&str; 1] = ["image_object_meshes"];

/// The longest side traced as the settings are changed, and for the object
/// (`I2O_PREVIEW_SIDE`, `I2O_FINAL_SIDE`).
pub(super) const SHOWN_SIDE: usize = 480;
const MADE_SIDE: usize = 1536;
/// The small copy a project keeps (`encode_trace_source`).
const KEPT_SIDE: usize = 1024;
const KEPT_BYTES: usize = 1 << 20;
/// Between objects shown side by side, in mm (`I2O_OBJECT_GAP`).
const GAP: f32 = 8.0;
/// A filament this near a colour is used for it, instead of a new one
/// (`IMAGE_TRACE_REUSE_DELTA_E`).
pub(super) const REUSED: f64 = 8.0;

/// The last picture opened, here or by "Trace to shapes"
/// ([`super::image_trace`]).
#[derive(Default)]
pub(super) struct Last(Mutex<Option<Arc<Source>>>);

pub(super) struct Source {
    id: u64,
    pub(super) picture: Picture,
    /// Made smaller, for the drawing beside the settings.
    pub(super) shown: Picture,
    pub(super) kept: Arc<Vec<u8>>,
    /// Its file's name without the ending.
    pub(super) name: String,
}

/// The picture a call carries, its small copy of at most so many `bytes` and
/// its file's name without the ending.
pub(super) fn picture_of(
    args: &Value,
    bytes: usize,
) -> Result<(Picture, Arc<Vec<u8>>, String), String> {
    let (data, file) = file_of(args)?;
    let picture = Picture::read(&data).map_err(|error| {
        fill(
            &tr("Image \"%1%\" can not be traced:\n%2%"),
            &[&file, &refused(error)],
        )
    })?;
    let kept = picture.small_png(KEPT_SIDE, bytes).unwrap_or_default();
    let name = Path::new(&file).file_stem().unwrap_or_default();
    Ok((picture, Arc::new(kept), name.to_string_lossy().into_owned()))
}

pub(super) fn words(said: &Said) -> String {
    said.fill(&tr(said.id))
}

pub(super) fn refused(error: OutlineError) -> String {
    match error {
        OutlineError::Said(said) => words(&said),
        // Not one of the things it knows to say.
        other => format!(
            "{}\n{other}",
            tr("The object could not be created from this image with these settings.")
        ),
    }
}

/// What a trace and the settings come to.
struct Shaped {
    silhouette: Silhouette,
    /// For a picture on the object: its colours and where they are.
    colours: Vec<[u8; 3]>,
    detail: Vec<Vec<ExPolygon>>,
    threshold: Option<u8>,
}

/// `ImageToObjectDialog::make_shape`.
fn shaped(picture: &Picture, settings: &Settings, side: usize) -> Result<Shaped, OutlineError> {
    let coloured = settings.in_colours();
    // Near the size it will have, so that specks are told by theirs; the
    // silhouette is sized exactly.
    let longest = settings.silhouette.longest_side;
    let (w, h) = (picture.width() as f64, picture.height() as f64);
    let traced = trace(
        picture,
        &trace::Params {
            colours: if coloured {
                usize::from(settings.picture_colours)
            } else {
                1
            },
            shape_from: settings.shape_from,
            threshold: (!settings.auto_threshold).then_some(settings.threshold),
            invert: settings.invert,
            blur: settings.blur,
            max_side: side,
            width: longest * (w / h).min(1.0),
            ..Default::default()
        },
    )?;
    let (levels, mut colours): (Vec<_>, Vec<_>) = (traced.levels.into_iter())
        .map(|level| (level.shape, level.colour))
        .unzip();
    let silhouette = Silhouette::of(&levels, &settings.silhouette)?;
    let mut detail = Vec::new();
    if coloured && !silhouette.is_empty() {
        for level in levels.iter().take(MAX_COLOURS) {
            detail.push(silhouette.place(level)?);
        }
    }
    colours.truncate(detail.len());
    Ok(Shaped {
        silhouette,
        colours,
        detail,
        threshold: traced.threshold,
    })
}

/// Gives the colours the filaments nearest to them where the person chose
/// none (`own`): 0 where the project has no colours.
fn follow(settings: &mut Settings, colours: &[[u8; 3]], own: &[bool], filaments: &[String]) {
    for (at, colour) in colours.iter().enumerate() {
        if !own.get(at).copied().unwrap_or(false) {
            settings.level_filaments[at] =
                nearest(*colour, filaments).map_or(0, |(number, _)| number as u8);
        }
    }
}

/// What the colours of a picture and the project's filaments come to
/// (`TraceFilamentPlan`).
#[derive(Debug, Default, PartialEq)]
struct Plan {
    /// The filament of each colour, from 1; 0 for none.
    filaments: Vec<usize>,
    /// The colours of those to add, after the last there is.
    add: Vec<String>,
    /// The filaments that get another colour.
    recolour: Vec<(usize, String)>,
}

/// `plan_trace_filaments`.
fn plan(colours: &[[u8; 3]], filaments: &[String], how: &str) -> Result<Plan, String> {
    let mut plan = Plan::default();
    match how {
        // One of a close colour is used, those just planned among them.
        "add" => {
            let mut now = filaments.to_vec();
            for colour in colours {
                if let Some((number, _)) = nearest(*colour, &now).filter(|near| near.1 <= REUSED) {
                    plan.filaments.push(number);
                    continue;
                }
                now.push(hex(*colour));
                plan.add.push(hex(*colour));
                plan.filaments.push(now.len());
            }
        }
        // The first colour on the first filament, and so on.
        "replace" => {
            for (at, colour) in colours.iter().enumerate() {
                match filaments.get(at) {
                    Some(held) if read(held) == Some(*colour) => {}
                    Some(_) => plan.recolour.push((at + 1, hex(*colour))),
                    None => plan.add.push(hex(*colour)),
                }
                plan.filaments.push(at + 1);
            }
        }
        "nearest" => {
            plan.filaments = (colours.iter())
                .map(|colour| nearest(*colour, filaments).map_or(0, |(number, _)| number))
                .collect();
        }
        other => return Err(format!("there is no way {other} to match filaments")),
    }
    Ok(plan)
}

/// The colours of the project's filaments, the mixed ones left out.
pub(super) fn filaments_of(model: &Model) -> Vec<String> {
    let mut colours = model.filament_colours();
    colours.truncate(model.filament_count());
    colours
}

/// The project's model; a new project's when it has nothing yet.
pub(super) fn model_of(stage: &Stage) -> Model {
    (stage.file.as_ref()).map_or_else(Model::new, |file| file.model.clone())
}

/// The settings a call carries, all within their limits, and which of the
/// colours' filaments the person chose.
fn settings_of(args: &Value) -> Result<(Settings, Vec<bool>), String> {
    let settings = (args.get("settings").and_then(Settings::from_json))
        .ok_or("the call carries no settings")?;
    let own = (args.get("own").and_then(Value::as_array))
        .map(|own| own.iter().map(|one| one == &json!(true)).collect())
        .unwrap_or_default();
    Ok((settings, own))
}

/// The picture's bytes and its name, from a file here (`path`) or, from a
/// page that is given no paths, as base64 (`data`, `name`).
fn file_of(args: &Value) -> Result<(Vec<u8>, String), String> {
    if let Some(data) = text(args, "data") {
        if data.len() / 4 * 3 > MAX_BYTES + 64 {
            return Err(tr("The image file is too large."));
        }
        let name = text(args, "name").unwrap_or_default().to_owned();
        return Ok((from_base64(data)?, name));
    }
    let path = needed(args, "path")?;
    let mut data = Vec::new();
    std::fs::File::open(path)
        .and_then(|file| file.take(MAX_BYTES as u64 + 1).read_to_end(&mut data))
        .map_err(|_| tr("The image file could not be read."))?;
    let name = Path::new(path).file_name().unwrap_or_default();
    Ok((data, name.to_string_lossy().into_owned()))
}

/// The picture a call carries as a PNG, its sides at most `side` long.
pub(super) fn png_of(args: &Value, side: usize) -> Result<Vec<u8>, String> {
    let (data, _) = file_of(args)?;
    let picture = Picture::read(&data).map_err(refused)?;
    (picture.smaller(side).png()).ok_or_else(|| tr("The image file could not be read."))
}

/// The number at the end of "Colour 3", in whatever language the project
/// was made: the part is found by it, not by the word.
fn level_named(name: &str) -> Option<usize> {
    let digits: String = name.chars().filter(char::is_ascii_digit).collect();
    let level: usize = digits.parse().ok()?;
    (1..=MAX_COLOURS).contains(&level).then(|| level - 1)
}

/// The settings an object was made with, its filaments as they are now.
fn settings_now(model: &Model, object: u64, recipe: &ImageRecipe) -> Result<Settings, String> {
    let mut settings = recipe.settings.clone();
    let group = model.image_group(object).map_err(|e| e.to_string())?;
    let objects: Vec<_> = (group.values())
        .filter_map(|id| model.objects().iter().find(|held| held.id() == *id))
        .collect();
    let number = |filament: Option<usize>| filament.unwrap_or(0).min(255) as u8;
    if let Some(first) = objects.first() {
        settings.body_filament = number(first.filament());
    }
    // The first part is the body.
    for part in objects
        .iter()
        .flat_map(|held| held.shape().parts().iter().skip(1))
    {
        if let Some(level) = part.name.as_deref().and_then(level_named) {
            settings.level_filaments[level] = number(part.own_filament);
        }
    }
    Ok(settings)
}

/// A shape as the page draws it: `role` says which colour of the page's it
/// has where it has no filament's.
fn layer(role: &str, shape: &[ExPolygon], colour: Option<String>) -> Value {
    let (d, view) = path_data(shape, 1e-6);
    json!({ "role": role, "d": d, "box": view, "colour": colour })
}

/// What is seen from above, and what the page says of it
/// (`refresh_preview_unchecked`).
fn seen(shaped: &Shaped, s: &Settings, filaments: &[String]) -> Result<Value, OutlineError> {
    let silhouette = &shaped.silhouette;
    let shape = &silhouette.shape;
    let body = colour_of(s.body_filament, filaments);
    let picture = |decoration: &[Vec<ExPolygon>], layers: &mut Vec<Value>| {
        for (level, shape) in decoration.iter().enumerate() {
            let colour = level_colour(s, shaped, level, filaments);
            layers.push(layer("picture", shape, Some(hex(colour))));
        }
    };
    let mut layers = Vec::new();
    let mut told = json!({ "width": silhouette.width, "height": silhouette.height, "fits": true });
    match s.kind {
        Kind::CookieCutter => {
            let p = s.cutter.printable();
            let sections = cutter::sections(shape, &p)?;
            layers.push(layer("handle", &sections.handle, None));
            layers.push(layer("blade", &sections.blade, None));
            told["handle_width"] = json!(p.handle_width);
            told["tall"] = json!(p.blade_height);
            told["braces"] = json!(sections.braces);
        }
        Kind::Box => {
            let p = s.box_.printable();
            let sections = boxes::sections(shape, &shaped.detail, &p)?;
            layers.push(layer("body", &sections.lid, body.map(hex)));
            picture(&sections.decoration, &mut layers);
            layers.push(layer("under", &sections.wall, None));
            told["overhang"] = json!(p.lid_overhang);
            told["tall"] = json!(p.height);
            told["lid_tall"] = json!(p.lid_thickness + p.lip_height);
            told["cavity"] = json!(!sections.cavity.is_empty());
            told["picture"] = json!(!sections.decoration.is_empty());
        }
        Kind::Clicker => {
            let p = s.clicker.printable();
            let sections = clicker::sections(shape, &shaped.detail, &p)?;
            layers.push(layer("body", &sections.cap, body.map(hex)));
            picture(&sections.decoration, &mut layers);
            layers.push(layer("under", &sections.body, None));
            let socket = if sections.fits { "socket" } else { "wrong" };
            layers.push(layer(socket, &sections.pocket, None));
            layers.push(layer("post", &sections.post, None));
            told["overhang"] = json!(p.cap_overhang);
            told["tall"] = json!(p.body_height);
            told["fits"] = json!(sections.fits);
            // The size at which its widest place takes the switch; none
            // where it does and the switch was moved off it.
            let (has, needs) = (sections.inscribed_radius, sections.needed_radius);
            if !sections.fits && has < needs && has > 0.0 {
                let larger = s.silhouette.longest_side * needs / has * 1.02;
                told["needs"] = json!(larger.ceil());
            }
        }
    }
    layers.push(layer("removed", &silhouette.removed, None));
    told["layers"] = json!(layers);
    Ok(told)
}

fn colour_of(filament: u8, filaments: &[String]) -> Option<[u8; 3]> {
    read(filaments.get(usize::from(filament).checked_sub(1)?)?)
}

/// The colour a level is shown in: its filament's, else its own.
fn level_colour(s: &Settings, shaped: &Shaped, level: usize, filaments: &[String]) -> [u8; 3] {
    let filament = s.level_filaments.get(level).copied().unwrap_or(0);
    (colour_of(filament, filaments))
        .or_else(|| shaped.colours.get(level).copied())
        .unwrap_or([128; 3])
}

/// The names of what is made, after the picture's (`generate`).
fn named(objects: &mut [Object], kind: Kind, picture: &str) {
    let picture = match picture {
        "" => tr("Image"),
        name => name.to_owned(),
    };
    let whats: &[&str] = match kind {
        Kind::CookieCutter => &["Cookie cutter"],
        Kind::Box => &["Box", "Lid"],
        Kind::Clicker => &["Clicker body", "Clicker cap"],
    };
    for (object, what) in objects.iter_mut().zip(whats) {
        object.name = format!("{picture} - {}", tr(what));
        for part in &mut object.parts {
            part.name = match part.level {
                None => object.name.clone(),
                Some(level) => fill(&tr("Colour %1%"), &[&(level + 1)]),
            };
        }
    }
}

impl Session {
    pub(super) fn image_objects_json(&self, name: &str, args: &Value) -> Result<Value, String> {
        match name {
            "image_object_open" => self.image_object_open(args),
            "image_object_preview" => self.image_object_preview(args),
            "image_object_match" => self.image_object_match(args),
            "image_object_make" => self.image_object_make(args),
            other => Err(format!("there is no call named {other}")),
        }
    }

    /// `image_object_meshes`: the objects of the settings, side by side as
    /// they are added, for the picture of them that is turned: for each part
    /// its colour (red, green and blue, 0 to 1), how many triangles it has
    /// and their corners, all as f32 but the counts, which are u32.
    pub(super) fn image_objects_bytes(&self, args: &Value) -> Result<Vec<u8>, String> {
        let source = self.source_shown(args)?;
        let (mut settings, own) = settings_of(args)?;
        let filaments = filaments_of(&model_of(&self.stage_of(args)?));
        let shaped = shaped(&source.shown, &settings, SHOWN_SIDE).map_err(refused)?;
        follow(&mut settings, &shaped.colours, &own, &filaments);
        let made = (settings.make(&shaped.silhouette, &shaped.detail)).map_err(refused)?;
        let mut out = Vec::new();
        let count = made
            .objects
            .iter()
            .map(|object| object.parts.len())
            .sum::<usize>();
        out.extend((count as u32).to_le_bytes());
        let mut next = 0.0f32;
        for object in &made.objects {
            let corners = || (object.parts.iter()).flat_map(|part| &part.mesh.vertices);
            let reach = |k: usize| {
                corners().fold([f32::MAX, f32::MIN], |[low, high], v| {
                    [low.min(v[k]), high.max(v[k])]
                })
            };
            let ([left, right], [front, back]) = (reach(0), reach(1));
            let by = [next - left, -(front + back) / 2.0, 0.0];
            next += right - left + GAP;
            for part in &object.parts {
                let colour = match part.level {
                    Some(level) => level_colour(&settings, &shaped, level, &filaments),
                    // Of the page's own where there is no filament.
                    None => colour_of(settings.body_filament, &filaments)
                        .filter(|_| settings.kind != Kind::CookieCutter)
                        .unwrap_or([184, 196, 214]),
                };
                out.extend(
                    colour
                        .iter()
                        .flat_map(|c| (f32::from(*c) / 255.0).to_le_bytes()),
                );
                out.extend((part.mesh.triangles.len() as u32).to_le_bytes());
                for corner in part.mesh.triangles.iter().flatten() {
                    let v = part.mesh.vertices[*corner as usize];
                    out.extend((0..3).flat_map(|k| (v[k] + by[k]).to_le_bytes()));
                }
            }
        }
        Ok(out)
    }

    /// The picture a call names; the session holds one.
    pub(super) fn source_shown(&self, args: &Value) -> Result<Arc<Source>, String> {
        let id = whole(args, "picture")?;
        (lock(&self.image_objects.0).clone())
            .filter(|source| source.id == id)
            .ok_or_else(|| "another image was opened meanwhile".into())
    }

    /// `image_object_open`: reads a picture (`path`, or `data` and `name`)
    /// and answers what the dialog shows of it, with the settings it starts
    /// with: those last used (`settings`), or the ones `object` was made
    /// with. Without a file the picture is the one the project keeps of
    /// `object`; `missing` when it keeps none.
    fn image_object_open(&self, args: &Value) -> Result<Value, String> {
        let stage = self.stage_of(args)?;
        let edited = match args.get("object").and_then(Value::as_u64) {
            Some(object) => {
                let file = stage.file.as_ref().ok_or("the project has no model")?;
                let recipe = (file.model.objects().iter())
                    .find(|held| held.id() == object)
                    .and_then(|held| held.image_recipe().cloned())
                    .ok_or("the object was not made of a picture")?;
                let settings = settings_now(&file.model, object, &recipe)?;
                Some((recipe, settings))
            }
            None => None,
        };
        let from_file = args.get("path").is_some() || args.get("data").is_some();
        let (picture, kept, name) = match &edited {
            Some((recipe, _)) if !from_file => match Picture::read(&recipe.picture) {
                Ok(picture) => (picture, recipe.picture.clone(), recipe.name.clone()),
                Err(_) => return Ok(json!({ "missing": true })),
            },
            _ => picture_of(args, KEPT_BYTES)?,
        };
        let mut settings = match &edited {
            Some((_, settings)) => settings.clone(),
            None => (args.get("settings").and_then(Settings::from_json)).unwrap_or_default(),
        };
        let limits: Vec<Value> = (settings.numbers().iter())
            .map(|n| json!([n.section, n.key, n.least, n.most]))
            .collect();
        let mut answer = self.hold_picture(picture, kept, name);
        answer["settings"] = settings.json();
        answer["limits"] = json!(limits);
        Ok(answer)
    }

    /// Holds a picture for the calls that follow, and answers what a dialog
    /// shows of it.
    pub(super) fn hold_picture(&self, picture: Picture, kept: Arc<Vec<u8>>, name: String) -> Value {
        let shown = picture.smaller(SHOWN_SIDE);
        let thumb = shown.png().unwrap_or_default();
        let mut last = lock(&self.image_objects.0);
        let id = last.as_ref().map_or(1, |source| source.id + 1);
        let answer = json!({
            "picture": id,
            "name": name,
            "size": [picture.width(), picture.height()],
            "alpha": picture.has_alpha(),
            "shown": format!("data:image/png;base64,{}", crate::hosts::base64(&thumb)),
        });
        *last = Some(Arc::new(Source {
            id,
            picture,
            shown,
            kept,
            name,
        }));
        answer
    }

    /// `image_object_preview`: what the settings come to, from above: its
    /// shapes, its sizes, the colours found with a filament for each, and
    /// what there is to say. `error` where there is nothing to make.
    fn image_object_preview(&self, args: &Value) -> Result<Value, String> {
        let source = self.source_shown(args)?;
        let (mut settings, own) = settings_of(args)?;
        let filaments = filaments_of(&model_of(&self.stage_of(args)?));
        let nothing = |error: String| Ok(json!({ "error": error, "filaments": filaments }));
        let shaped = match shaped(&source.shown, &settings, SHOWN_SIDE) {
            Ok(shaped) => shaped,
            Err(error) => return nothing(refused(error)),
        };
        let warnings: Vec<String> = shaped.silhouette.warnings.iter().map(words).collect();
        if shaped.silhouette.is_empty() {
            return nothing(warnings.join("\n"));
        }
        follow(&mut settings, &shaped.colours, &own, &filaments);
        let mut answer = match seen(&shaped, &settings, &filaments) {
            Ok(answer) => answer,
            Err(error) => return nothing(refused(error)),
        };
        answer["threshold"] = json!(shaped.threshold);
        answer["warnings"] = json!(warnings);
        answer["filaments"] = json!(filaments);
        answer["colours"] = (shaped.colours.iter().zip(settings.level_filaments))
            .map(|(colour, filament)| json!({ "colour": hex(*colour), "filament": filament }))
            .collect();
        Ok(answer)
    }

    /// `image_object_match`: which filaments `colours` go to by `how`:
    /// "add" (new ones), "replace" (the first ones' colours) or "nearest",
    /// and what has to be done to the project's filaments for it.
    fn image_object_match(&self, args: &Value) -> Result<Value, String> {
        let colours: Vec<[u8; 3]> = (args.get("colours").and_then(Value::as_array))
            .into_iter()
            .flatten()
            .filter_map(|colour| read(colour.as_str()?))
            .take(MAX_COLOURS)
            .collect();
        let filaments = filaments_of(&model_of(&self.stage_of(args)?));
        let plan = plan(&colours, &filaments, needed(args, "how")?)?;
        Ok(json!({
            "filaments": plan.filaments,
            "add": plan.add,
            "recolour": plan.recolour,
            "count": filaments.len(),
        }))
    }

    /// `image_object_make`, one step of the history: adds the objects of the
    /// settings, or with `object` puts them in its place and in that of what
    /// was made with it; with `fit_test` adds the clicker's test pieces.
    /// Answers as an edit does, with their copies (`made`), what there is to
    /// say (`warnings`) and the settings for the next time (`settings`).
    fn image_object_make(&self, args: &Value) -> Result<Value, String> {
        let source = self.source_shown(args)?;
        let (mut settings, own) = settings_of(args)?;
        let stage = self.stage_of(args)?;
        let mut model = model_of(&stage);
        let filaments = filaments_of(&model);
        let count = model.filament_count();
        let (objects, warnings) = if args.get("fit_test") == Some(&json!(true)) {
            (fit_test(&settings)?, Vec::new())
        } else {
            objects_of(&source, &mut settings, &own, &filaments)?
        };
        let fit = |filament: u8| Some(usize::from(filament)).filter(|f| (1..=count).contains(f));
        let edited = args.get("object").and_then(Value::as_u64);
        // The dialog has no filament for a cutter: one that is changed keeps
        // what it had.
        let body = match (settings.kind, edited) {
            _ if args.get("fit_test") == Some(&json!(true)) => None,
            (Kind::CookieCutter, None) => None,
            (Kind::CookieCutter, Some(object)) => {
                let group = model.image_group(object).map_err(|e| e.to_string())?;
                (group.values().next())
                    .and_then(|id| model.objects().iter().find(|held| held.id() == *id))
                    .and_then(|held| held.filament())
            }
            _ => fit(settings.body_filament),
        };
        let group = new_group();
        let new: Vec<ImageObject> = (0u32..)
            .zip(objects)
            .map(|(index, object)| ImageObject {
                name: object.name,
                filament: body,
                parts: (object.parts.into_iter())
                    .map(|part| ImageObjectPart {
                        name: part.name,
                        mesh: part.mesh,
                        filament: part
                            .level
                            .and_then(|level| fit(*settings.level_filaments.get(level)?)),
                    })
                    .collect(),
                recipe: (args.get("fit_test") != Some(&json!(true))).then(|| {
                    Arc::new(ImageRecipe {
                        group: group.clone(),
                        index,
                        name: source.name.clone(),
                        settings: settings.clone(),
                        picture: source.kept.clone(),
                    })
                }),
            })
            .collect();
        let bed = stage.bed();
        let (step, made) = match edited {
            Some(object) => (
                "Edit image object",
                model.replace_image_objects(bed.as_ref(), object, new),
            ),
            None => {
                let plate = (args.get("plate").and_then(Value::as_u64))
                    .map(|plate| plate as u32)
                    .or(stage.plate)
                    .filter(|id| model.plates().iter().any(|plate| plate.id() == *id));
                (
                    "Image to object",
                    model.add_image_objects(bed.as_ref(), plate, new),
                )
            }
        };
        let made = made.map_err(|error| tr(&error.to_string()))?;
        let mut answer = self.embossed(&stage, model, step, false, None, None)?;
        answer["made"] = json!(made);
        answer["warnings"] = json!(warnings);
        answer["settings"] = settings.json();
        Ok(answer)
    }
}

/// `finish_fit_test`.
fn fit_test(settings: &Settings) -> Result<Vec<Object>, String> {
    let mut objects = clicker::fit_test(&settings.clicker).map_err(refused)?;
    let names = ["Clicker fit test - switch", "Clicker fit test - cap"];
    for (object, name) in objects.iter_mut().zip(names) {
        object.name = tr(name);
        for part in &mut object.parts {
            part.name = object.name.clone();
        }
    }
    Ok(objects)
}

/// `finish_unchecked`: the objects from the whole picture, and what there is
/// to say about them.
fn objects_of(
    source: &Source,
    settings: &mut Settings,
    own: &[bool],
    filaments: &[String],
) -> Result<(Vec<Object>, Vec<String>), String> {
    let mut fine = shaped(&source.picture, settings, MADE_SIDE).map_err(refused)?;
    if fine.silhouette.is_empty() {
        let why = fine.silhouette.warnings.first().map(words);
        return Err(why.unwrap_or_else(|| tr("The object could not be created.")));
    }
    // The colours are those the dialog shows, found by their value: the fine
    // trace can lack one that was only specks, and by the order every one
    // after it would have another's filament.
    let mut rows = 0;
    if settings.in_colours() {
        let shown = shaped(&source.shown, settings, SHOWN_SIDE).map_err(refused)?;
        follow(settings, &shown.colours, own, filaments);
        rows = shown.colours.len();
        if rows > 0 {
            let mut detail = vec![Vec::new(); rows];
            let places = match_colours(&fine.colours, &shown.colours);
            for (level, place) in fine.detail.drain(..).zip(places) {
                detail[place].extend(level);
            }
            (fine.detail, fine.colours) = (detail, shown.colours);
        }
    }
    let mut made = (settings.make(&fine.silhouette, &fine.detail)).map_err(refused)?;
    named(&mut made.objects, settings.kind, &source.name);
    let mut warnings: Vec<String> = made.warnings.iter().map(words).collect();
    for row in 0..rows {
        let parts = || made.objects.iter().flat_map(|object| &object.parts);
        if !parts().any(|part| part.level == Some(row)) {
            warnings.push(fill(
                &tr(
                    "Colour %1% of the picture is only in details too small to print and was left out.",
                ),
                &[&(row + 1)],
            ));
        }
    }
    Ok((made.objects, warnings))
}

#[cfg(test)]
mod tests;
