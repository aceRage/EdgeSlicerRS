//! "Apply image fill...": a picture or a gradient on a part, printed with the
//! filaments that are loaded (ImageFillDialog.cpp, Plater.cpp
//! `apply_image_fill`; `edge_engine::ImageFill`).
//!
//! The page has the picture's file, whatever kind its browser can show, and
//! sends its pixels as PNG; it is read and written anew here before anything
//! else is done with it. It is held until another one is chosen, and goes into
//! the project with "Apply".

use std::sync::{Arc, Mutex};

use edge_engine::{ImageFill, Picture, Projecting};
use serde_json::{Value, json};

use super::{Session, export::from_base64, i18n::tr, lock, needed, whole};

/// The calls answered here.
pub(super) const JSON: [&str; 4] = [
    "image_fill_open",
    "image_fill_picture",
    "image_fill_preview",
    "image_fill_apply",
];

/// The largest picture taken, as many bytes as a project's may have, in base64.
const MOST_TEXT: usize = (64 << 20) / 3 * 4 + 64;
/// The longest side of one read from any file, as the page makes its own
/// (image-fill.js).
const LONGEST: usize = 4096;
/// How many places across and up the preview has (`PREVIEW_PX`).
const PREVIEW: usize = 160;

/// The picture chosen last.
#[derive(Default)]
pub(super) struct Chosen(Mutex<Option<Arc<Picture>>>);

fn named(projecting: Projecting) -> &'static str {
    match projecting {
        Projecting::Flat => "flat",
        Projecting::Wrapped => "wrapped",
        Projecting::Texture => "texture",
        Projecting::Box => "box",
    }
}

fn said(fill: &ImageFill) -> Value {
    json!({
        "picture": fill.picture,
        "gradient": fill.gradient.map(|three| if three { 3 } else { 2 }),
        "projecting": named(fill.projecting),
        "axis": fill.axis,
        "through": fill.through,
        "from_negative": fill.from_negative,
        "reads_outside": fill.reads_outside,
        "mirror": fill.mirror,
        "only": fill.only,
        "filaments": fill.filaments,
        "detail": fill.detail,
        "offset": fill.offset.map(|by| (by * 1000.0).round() / 10.0),
        "scale": (fill.scale * 1000.0).round() / 10.0,
        "turned": fill.turned,
        "keep_aspect": fill.keep_aspect,
        "repeat": fill.repeat,
        "tops": fill.tops,
        "walls": fill.walls,
        "stripes": fill.stripes,
        "swing": fill.swing,
    })
}

/// What the page has set, within the bounds of the reference's boxes.
fn read(args: &Value) -> Result<ImageFill, String> {
    let own = args.get("fill").ok_or("nothing is said of the fill")?;
    let on = |key: &str| own.get(key).and_then(Value::as_bool) == Some(true);
    let number = |value: Option<&Value>, low: f64, high: f64, usual: f64| {
        (value.and_then(Value::as_f64))
            .filter(|value| value.is_finite())
            .map_or(usual, |value| value.clamp(low, high)) as f32
    };
    let pair = |key: &str, at: usize| own.get(key).and_then(|pair| pair.get(at));
    let projecting = match own.get("projecting").and_then(Value::as_str) {
        Some("wrapped") => Projecting::Wrapped,
        Some("texture") => Projecting::Texture,
        Some("box") => Projecting::Box,
        _ => Projecting::Flat,
    };
    let filaments = (own.get("filaments").and_then(Value::as_array))
        .map(|all| {
            all.iter()
                .filter_map(Value::as_u64)
                .map(|one| one as usize)
                .collect()
        })
        .unwrap_or_default();
    let gradient = own.get("gradient").and_then(Value::as_u64);
    Ok(ImageFill {
        picture: (own.get("picture").and_then(Value::as_str))
            .filter(|_| gradient.is_none())
            .map(str::to_owned),
        gradient: gradient.map(|stops| stops >= 3),
        projecting,
        axis: own.get("axis").and_then(Value::as_u64).unwrap_or(2).min(2) as usize,
        through: on("through"),
        from_negative: on("from_negative"),
        reads_outside: on("reads_outside"),
        mirror: [0, 1].map(|at| pair("mirror", at).and_then(Value::as_bool) == Some(true)),
        only: own.get("only").and_then(Value::as_u64).unwrap_or(0) as usize,
        filaments,
        detail: number(own.get("detail"), 0.0, 50.0, 1.0),
        offset: [0, 1].map(|at| number(pair("offset", at), -100.0, 100.0, 0.0) / 100.0),
        scale: number(own.get("scale"), 1.0, 1000.0, 100.0) / 100.0,
        turned: number(own.get("turned"), -180.0, 180.0, 0.0),
        keep_aspect: on("keep_aspect"),
        repeat: on("repeat"),
        tops: on("tops"),
        walls: on("walls"),
        stripes: on("stripes"),
        swing: number(own.get("swing"), 5.0, 80.0, 40.0).round() as i32,
    })
}

impl Session {
    pub(super) fn image_fill_json(&self, name: &str, args: &Value) -> Result<Value, String> {
        match name {
            "image_fill_open" => self.image_fill_open(args),
            "image_fill_picture" => self.image_fill_picture(args),
            "image_fill_preview" => self.image_fill_preview(args),
            "image_fill_apply" => self.image_fill_apply(args),
            other => Err(format!("there is no call named {other}")),
        }
    }

    /// `image_fill_open { project, object, part }`: what the part is set to,
    /// or what the window begins with; the colours of the loaded filaments,
    /// those painted on the part and the size of the picture it has.
    fn image_fill_open(&self, args: &Value) -> Result<Value, String> {
        let stage = self.stage_of(args)?;
        let model = &stage.file.as_ref().ok_or("there is no object")?.model;
        let now = model
            .image_fill(whole(args, "object")?, whole(args, "part")?)
            .map_err(|e| tr(&e.to_string()))?;
        let mut colours = model.filament_colours();
        colours.truncate(model.filament_count());
        let mut own = said(&now.fill);
        let mut size = None;
        if let Some(name) = &now.fill.picture {
            match model.picture(name) {
                Some(Ok(picture)) => {
                    size = Some(picture.size());
                    *lock(&self.image_fill.0) = Some(Arc::new(picture));
                }
                // It is not in the project any more: another is to be chosen.
                _ => own["picture"] = Value::Null,
            }
        }
        Ok(json!({ "fill": own, "colours": colours, "painted": now.painted, "size": size }))
    }

    /// `image_fill_picture`: takes a picture, a PNG in base64 (`data`) or a
    /// PNG or JPEG as "Image to object" is given one (`file`, one dropped on
    /// the plates), and answers its name and its size.
    fn image_fill_picture(&self, args: &Value) -> Result<Value, String> {
        if let Some(file) = args.get("file") {
            let png = super::image_objects::png_of(file, LONGEST)?;
            return self.image_fill_taken(Picture::read(&png));
        }
        let text = needed(args, "data")?;
        if text.len() > MOST_TEXT {
            return Err(tr("This image could not be read."));
        }
        self.image_fill_taken(from_base64(text).and_then(|file| Picture::read(&file)))
    }

    fn image_fill_taken(&self, picture: Result<Picture, String>) -> Result<Value, String> {
        let picture =
            picture.map_err(|why| format!("{} ({why})", tr("This image could not be read.")))?;
        let said = json!({ "picture": picture.name(), "size": picture.size() });
        *lock(&self.image_fill.0) = Some(Arc::new(picture));
        Ok(said)
    }

    /// The picture `fill` names: the one chosen last or one the project has.
    fn image_fill_named(
        &self,
        model: &edge_engine::Model,
        fill: &ImageFill,
    ) -> Result<Option<Arc<Picture>>, String> {
        let Some(name) = &fill.picture else {
            return Ok(None);
        };
        if let Some(own) = &*lock(&self.image_fill.0)
            && own.name() == name
        {
            return Ok(Some(own.clone()));
        }
        match model.picture(name) {
            Some(Ok(picture)) => Ok(Some(Arc::new(picture))),
            _ => Err(tr("This image could not be read.")),
        }
    }

    /// `image_fill_preview { project, object, part, fill }`: how it looks in
    /// the filaments, as their numbers from the top left, 0 where there is no
    /// picture.
    fn image_fill_preview(&self, args: &Value) -> Result<Value, String> {
        let stage = self.stage_of(args)?;
        let model = &stage.file.as_ref().ok_or("there is no object")?.model;
        let fill = read(args)?;
        let picture = self.image_fill_named(model, &fill)?;
        let own = model
            .image_fill_preview(
                (whole(args, "object")?, whole(args, "part")?),
                &fill,
                picture.as_deref(),
                PREVIEW,
            )
            .map_err(|e| tr(&e.to_string()))?;
        Ok(json!({
            "side": PREVIEW,
            "places": own.places,
            "filaments": own.filaments,
            "facets": own.facets,
            "cuts": own.cuts,
        }))
    }

    /// `image_fill_apply { project, object, part, fill }`: one step of the
    /// history; answers as every edit does, with the count of facets and
    /// filaments.
    fn image_fill_apply(&self, args: &Value) -> Result<Value, String> {
        let stage = self.stage_of(args)?;
        let bed = stage.bed();
        let mut model = (stage.file.as_ref())
            .ok_or("there is no object")?
            .model
            .clone();
        let (object, part) = (whole(args, "object")?, whole(args, "part")?);
        let fill = read(args)?;
        let picture = self.image_fill_named(&model, &fill)?;
        let filled = model
            .set_image_fill(bed.as_ref(), object, part, &fill, picture.as_deref())
            .map_err(|e| tr(&e.to_string()))?;
        let mut said = self.embossed(&stage, model, "Apply image fill", false, Some(part), None)?;
        said["facets"] = json!(filled.facets);
        said["filaments"] = json!(filled.filaments);
        Ok(said)
    }
}

#[cfg(test)]
mod tests;
