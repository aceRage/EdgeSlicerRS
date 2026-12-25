//! "Texture displacement" (Gizmos/GLGizmoTextureDisplacement.cpp): the
//! layers of texture of a part, their images, and "Bake"
//! (`edge_engine::textured`). Where a layer lies is painted with the paint
//! tool ([`super::paint`], kind `texture`).
//!
//! What is here is the reference's "Standard" mode: a texture is chosen,
//! painted, and baked by the pipeline that cuts the mesh itself.

use std::{path::PathBuf, sync::Arc, sync::atomic::Ordering};

use edge_engine::{
    PaintKind, PartKind,
    textured::{Image, clear_frame, edge_for, framed, layer_of, unwrapped::UNWRAPPED},
};
use edge_engine::{TextureLayer, Textures};
use serde_json::{Map, Value, json};

mod unwrap;
pub(super) use unwrap::Known;

use super::{
    Session,
    export::from_base64,
    i18n::{fill, tr},
    needed, text, whole,
};

/// The calls answered here.
pub(super) const JSON: [&str; 3] = ["texture_state", "texture_edit", "texture_bake"];
/// The calls here answered in bytes.
pub(super) const BYTES: [&str; 2] = ["texture_image", "texture_unwrap"];

/// The largest file read as a texture.
const MOST_BYTES: u64 = 64 << 20;

/// What a layer says that can be changed here, with what it may be from and
/// to; a flag has none.
const SAYS: [(&str, Option<[f64; 2]>); 12] = [
    ("depth_mm", Some([0.01, 10.0])),
    ("tiling_scale", Some([0.2, 200.0])),
    ("rotation_deg", Some([0.0, 360.0])),
    ("midlevel", Some([0.0, 10.0])),
    ("smoothing", Some([0.0, 1.0])),
    ("invert", None),
    ("tile_enabled", None),
    // Whole numbers.
    ("tile_method", Some([0.0, 1.0])),
    ("projection_method", Some([0.0, 3.0])),
    ("blend_mode", Some([0.0, 4.0])),
    ("lscm_seam_angle_deg", Some(unwrap::ANGLES)),
    ("name", None),
];

/// A layer as `TextureDisplacementLayer` starts one.
fn new_layer(slot: u8, name: &str) -> Map<String, Value> {
    let says = json!({
        "slot": slot, "name": name, "path": "", "path_in_3mf": "",
        "depth_mm": 0.4, "tiling_scale": 12.5, "rotation_deg": 0.0, "offset": [0.0, 0.0],
        "invert": false, "midlevel": 0.0, "smoothing": 0.0,
        "tile_enabled": true, "tile_method": 0, "projection_method": 0, "blend_mode": 0,
    });
    match says {
        Value::Object(says) => says,
        _ => Map::new(),
    }
}

fn fail(why: impl std::fmt::Display) -> String {
    tr(&why.to_string())
}

impl Session {
    pub(super) fn texture_json(&self, name: &str, args: &Value) -> Result<Value, String> {
        match name {
            "texture_state" => self.texture_state(args),
            "texture_edit" => self.texture_edit(args),
            "texture_bake" => self.texture_bake(args),
            other => Err(format!("there is no call named {other}")),
        }
    }

    /// The image of a layer (`object`, `part`, `slot`) or of the library
    /// (`library`: its name), as a file.
    pub(super) fn texture_bytes(&self, name: &str, args: &Value) -> Result<Vec<u8>, String> {
        if name == "texture_unwrap" {
            return self.texture_unwrap(args);
        }
        if name != "texture_image" {
            return Err(format!(
                "there is no call named {name} that answers in bytes"
            ));
        }
        if let Some(name) = text(args, "library") {
            return self.library_texture(name);
        }
        let textures = self.textures_of(args)?;
        let slot = whole(args, "slot")?;
        (textures.layers.iter())
            .find(|layer| layer.slot().map(u64::from) == Some(slot))
            .and_then(|layer| layer.image.as_deref().cloned())
            .ok_or_else(|| "the layer has no image".into())
    }

    /// Where the textures that come with the profiles are ("Built-in").
    fn texture_library(&self) -> Option<PathBuf> {
        let dir = self.profiles()?.parent()?.join("textures/displacement");
        dir.is_dir().then_some(dir)
    }

    fn library_names(&self) -> Vec<String> {
        let files = self.texture_library().and_then(|dir| dir.read_dir().ok());
        let mut names: Vec<String> = (files.into_iter().flatten())
            .filter_map(|file| file.ok()?.file_name().into_string().ok())
            .filter_map(|name| Some(name.strip_suffix(".png")?.to_owned()))
            .collect();
        names.sort_unstable();
        names
    }

    fn library_texture(&self, name: &str) -> Result<Vec<u8>, String> {
        // One of those listed, and nothing a name could lead to.
        if !self.library_names().iter().any(|known| known == name) {
            return Err(tr("Could not load the selected texture."));
        }
        let path = (self.texture_library()).map(|dir| dir.join(format!("{name}.png")));
        path.filter(|path| path.metadata().is_ok_and(|file| file.len() <= MOST_BYTES))
            .and_then(|path| std::fs::read(path).ok())
            .ok_or_else(|| tr("Could not load the selected texture."))
    }

    fn textures_of(&self, args: &Value) -> Result<Textures, String> {
        let stage = self.stage_of(args)?;
        let file = stage.file.as_ref().ok_or("the project has no model")?;
        let own = (file.model)
            .textures(whole(args, "object")?, whole(args, "part")?)
            .map_err(fail)?;
        Ok(own.as_deref().cloned().unwrap_or_default())
    }

    /// What the panel shows of the object of the copy `copy`: its part with
    /// layers, else `part`, else the first that is printed; the layers, how
    /// finely they are baked, and the textures there are.
    fn texture_state(&self, args: &Value) -> Result<Value, String> {
        let stage = self.stage_of(args)?;
        let file = stage.file.as_ref().ok_or("the project has no model")?;
        let model = &file.model;
        let copy = whole(args, "copy")?;
        let object = (model.objects().iter())
            .find(|object| object.copies().iter().any(|held| held.id() == copy))
            .ok_or_else(|| format!("there is no copy {copy}"))?;
        let shape = object.shape();
        let printed: Vec<_> = (shape.parts().iter().zip(shape.part_ids()))
            .filter(|(part, _)| part.kind == PartKind::Normal)
            .collect();
        let wanted = args.get("part").and_then(Value::as_u64);
        let (part, id) = (printed.iter().find(|(_, id)| Some(**id) == wanted))
            .or_else(|| printed.iter().find(|(part, _)| part.textures().is_some()))
            .or_else(|| printed.first())
            .ok_or("the object has no printed part to paint")?;
        let own = part
            .textures()
            .map(|own| (**own).clone())
            .unwrap_or_default();
        let work = model.texturing(object.id(), **id).map_err(fail)?;
        let layers: Vec<Value> = (own.layers.iter())
            .filter_map(|layer| {
                let slot = layer.slot()?;
                let mut says = new_layer(slot, "");
                for (key, value) in &mut says {
                    if let Some(own) = layer.says.get(key) {
                        value.clone_from(own);
                    }
                }
                // Where the file was is nobody's business.
                says.remove("path");
                says.remove("path_in_3mf");
                let image = layer.image.as_deref().map(|image| Image::from_png(image));
                says.insert("known".into(), json!(layer_of(&layer.says).is_some()));
                says.insert("framed".into(), json!(framed(&layer.says)));
                says.insert("image".into(), json!(matches!(image, Some(Ok(_)))));
                if says["projection_method"] == json!(UNWRAPPED) {
                    let own =
                        unwrap::state(&layer.says, (&part.mesh, &part.transform), &work, slot);
                    says.insert("unwrap".into(), own);
                }
                says.insert(
                    "painted".into(),
                    json!(part.has_paint(PaintKind::Texture(slot))),
                );
                Some(Value::Object(says))
            })
            .collect();
        let option = |key: &str| own.options.get(key).and_then(Value::as_f64);
        let placed = match object.copies().first() {
            Some(copy) => part.transform.then(&copy.transform()),
            None => part.transform,
        };
        Ok(json!({
            "object": object.id(),
            "part": id,
            "name": model.part_name(object.id(), **id).map_err(fail)?,
            "parts": printed.len(),
            // Another mesh has another number.
            "mesh": Arc::as_ptr(&part.mesh) as usize as u64 % (1 << 52),
            "triangles": part.mesh.triangles.len(),
            // It is no longer a text or a drawing once it is baked.
            "text": part.text.is_some(),
            "svg": part.svg.is_some(),
            "layers": layers,
            "most": PaintKind::TEXTURES,
            "edge": option("v2_refine_mm").filter(|edge| *edge > 0.0),
            "own_edge": edge_for(&part.mesh, &placed),
            "budget": option("v2_max_triangles_k").filter(|many| *many >= 0.0).unwrap_or(750.0),
            "library": self.library_names(),
        }))
    }

    /// Changes the layers of a part (`object`, `part`), one step of the
    /// history:
    ///
    /// - `add`: a new one on top, with the first texture there is
    ///   ("+ Add layer"); answers its `slot`;
    /// - `remove`, `slot`: with its paint;
    /// - `move`, `slot`, `by` (−1 earlier, 1 later);
    /// - `image`, `slot`, and `library` (a name) or `data` (a PNG in
    ///   base64) with `name`;
    /// - `set`, `slot`, `says`: any of [`SAYS`];
    /// - `unframe`, `slot`: lets go of its projection frame ("Clear");
    /// - `fineness`: `edge` (mm, null for what suits the part), `budget`
    ///   (thousands of triangles);
    /// - what is done to a layer that is unwrapped ([`unwrap::EDITS`]).
    fn texture_edit(&self, args: &Value) -> Result<Value, String> {
        let stage = self.stage_of(args)?;
        let file = stage.file.as_ref().ok_or("the project has no model")?;
        let (object, part) = (whole(args, "object")?, whole(args, "part")?);
        let mut own = self.textures_of(args)?;
        let op = needed(args, "op")?;
        let at = match op {
            "add" | "fineness" => 0,
            _ => {
                let slot = whole(args, "slot")?;
                (own.layers.iter())
                    .position(|layer| layer.slot().map(u64::from) == Some(slot))
                    .ok_or("the layer is gone")?
            }
        };
        let mut made = Value::Null;
        let step = match op {
            "add" => {
                let free = (0..PaintKind::TEXTURES as u8)
                    .find(|slot| own.layers.iter().all(|layer| layer.slot() != Some(*slot)))
                    .ok_or_else(|| tr("Maximum number of texture displacement layers reached."))?;
                let first = self.library_names().into_iter().next();
                let image = first
                    .as_ref()
                    .and_then(|name| self.library_texture(name).ok());
                own.layers.push(TextureLayer {
                    says: new_layer(free, first.as_deref().unwrap_or_default()),
                    image: image.map(Arc::new),
                });
                made = json!(free);
                "Add texture displacement layer"
            }
            "remove" => {
                own.layers.remove(at);
                "Remove texture displacement layer"
            }
            "move" => {
                let by = args.get("by").and_then(Value::as_i64).unwrap_or(0).signum();
                let to = at.saturating_add_signed(by as isize);
                if to >= own.layers.len() || to == at {
                    return Err("the layer is at the end already".into());
                }
                own.layers.swap(at, to);
                "Reorder texture displacement layers"
            }
            "image" => {
                let (name, image) = match text(args, "library") {
                    Some(name) => (name, self.library_texture(name)?),
                    None => (
                        text(args, "name").unwrap_or_default(),
                        from_base64(needed(args, "data")?)?,
                    ),
                };
                Image::from_png(&image).map_err(|_| tr("Could not load the selected texture."))?;
                let layer = &mut own.layers[at];
                layer.says.insert("name".into(), json!(name));
                layer.says.insert("path".into(), json!(""));
                layer.image = Some(Arc::new(image));
                "Change texture displacement texture"
            }
            "set" => {
                let says = args.get("says").and_then(Value::as_object);
                for (key, value) in says.ok_or("says was not given")? {
                    let (_, limits) = (SAYS.iter().find(|(known, _)| known == key))
                        .ok_or_else(|| format!("a layer has no {key}"))?;
                    let value = match (limits, value) {
                        (Some([least, most]), Value::Number(number)) => {
                            let number = number.as_f64().unwrap_or(*least).clamp(*least, *most);
                            match key.ends_with("_method") || key == "blend_mode" {
                                true => json!(number as u64),
                                false => json!(number),
                            }
                        }
                        (None, Value::Bool(_)) if key != "name" => value.clone(),
                        (None, Value::String(_)) if key == "name" => value.clone(),
                        _ => return Err(format!("{key} cannot be {value}")),
                    };
                    own.layers[at].says.insert(key.clone(), value);
                }
                "Texture displacement"
            }
            "unframe" => {
                clear_frame(&mut own.layers[at].says);
                "Texture displacement"
            }
            "fineness" => {
                let edge = args.get("edge").and_then(Value::as_f64);
                let budget = args.get("budget").and_then(Value::as_f64).unwrap_or(750.0);
                let edge = edge.map_or(0.0, |edge| edge.clamp(0.05, 5.0));
                own.options.insert("v2_refine_mm".into(), json!(edge));
                own.options.insert(
                    "v2_max_triangles_k".into(),
                    json!(budget.round().clamp(1.0, 4000.0) as u64),
                );
                "Texture displacement"
            }
            other if unwrap::EDITS.contains(&other) => {
                self.unwrap_edit(other, args, &mut own, at, (&file.model, object, part))?
            }
            other => return Err(format!("there is no texture edit {other}")),
        };
        let mut model = file.model.clone();
        model
            .set_textures(stage.bed().as_ref(), object, part, own)
            .map_err(fail)?;
        let merge = args.get("merge").and_then(Value::as_bool) == Some(true);
        let mut answer = self.embossed(&stage, model, step, merge, Some(part), None)?;
        answer["slot"] = made;
        Ok(answer)
    }

    /// "Bake": relief of every layer that is painted, one step of the
    /// history (`TextureDisplacementBakeJob`). `mesh_progress` says how far
    /// it is, `mesh_cancel` calls it off. The project may be worked on
    /// meanwhile, as in the reference: the relief goes into the part as it
    /// then is. A part whose own mesh, layers or paint are others by then
    /// is left alone, where the reference puts the relief of the old ones in
    /// their place.
    fn texture_bake(&self, args: &Value) -> Result<Value, String> {
        let stage = self.stage_of(args)?;
        let file = stage.file.as_ref().ok_or("the project has no model")?;
        let (object, part) = (whole(args, "object")?, whole(args, "part")?);
        if file.model.textured(object, part).map_err(fail)?.is_empty() {
            return Err(tr("Nothing is painted, there is nothing to bake."));
        }
        let work = file.model.texturing(object, part).map_err(fail)?;
        let (id, cancel, progress) = self.mesh_start();
        let made = work.bake(
            &|done| progress.store((done * 100.0) as i32, Ordering::Relaxed),
            &|| cancel.load(Ordering::Relaxed),
        );
        self.mesh_ended(id, &cancel)?;
        let made = made.ok().flatten().ok_or_else(|| {
            tr("The bake produced no displacement, so nothing was changed and the paint was kept. Check that the painted layer has a texture and a non-zero depth.")
        })?;
        let stage = self.stage_of(args)?;
        let file = stage.file.as_ref().ok_or("the project has no model")?;
        if !(file.model.still_textured_as(object, part, &work)).unwrap_or(false) {
            return Err("The part was changed while it was baked, so nothing was baked.".into());
        }
        let (before, after) = (file.model.mesh_of_part(object, Some(part)), made.mesh());
        let before = before.map_err(fail)?.1.triangles.len();
        let counts = format!("{before} → {}", after.triangles.len());
        let mut note = (fill(&tr("Triangles: %1%\n"), &[&counts]))
            .trim()
            .to_owned();
        if let Some((takes, kept)) = made.limited {
            let count = |many: usize| match many {
                1_000_000.. => format!("{:.1} M", many as f64 / 1e6),
                _ => format!("{} k", many / 1000),
            };
            note.push(' ');
            note.push_str(&fill(&tr("The triangle budget limited the detail: this resolution needs %1% triangles, the budget kept %2%. Raise Budget or use a coarser Resolution for the full detail."), &[&count(takes), &count(kept)]));
        }
        if made.relaid {
            note.push(' ');
            note.push_str("The painted area is not the one that was unwrapped, so its islands were laid out anew.");
        }
        let mut model = file.model.clone();
        model
            .set_textured(stage.bed().as_ref(), object, part, made)
            .map_err(fail)?;
        let step = "Bake texture displacement";
        let mut answer = self.embossed(&stage, model, step, false, Some(part), None)?;
        answer["note"] = json!(note);
        Ok(answer)
    }
}

#[cfg(test)]
mod tests;
