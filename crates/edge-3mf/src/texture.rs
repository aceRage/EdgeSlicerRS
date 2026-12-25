//! The layers of texture of a part, in a project file: what each says of
//! itself, `Metadata/texture_displacement/N.json`, named by the part's
//! metadata, and their images beside it (bbs_3mf.cpp
//! `add_texture_displacement`, `_apply_texture_displacement`;
//! TextureDisplacement.cpp `texture_displacement_layers_to_json`). Where
//! each lies is painted ([`crate::PaintKind::Texture`]).

use std::{collections::HashMap, sync::Arc};

use serde_json::{Map, Value};

use crate::{
    Object, PaintKind, Project,
    kept::{Entry, KeptFile},
};

/// The part's metadata that names its entry.
pub(crate) const KEY: &str = "texture_displacement";
const DIR: &str = "Metadata/texture_displacement/";
const IMAGE: &str = "path_in_3mf";

/// What a part's layers say, as the reference writes it: what is not read
/// here is kept with the rest.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Textures {
    /// How they are baked (`TextureDisplacementOptions`).
    pub options: Map<String, Value>,
    /// From the one that lies on the surface up.
    pub layers: Vec<TextureLayer>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextureLayer {
    /// `depth_mm`, `tiling_scale` and so on.
    pub says: Map<String, Value>,
    /// Its image, a file as it was chosen.
    pub image: Option<Arc<Vec<u8>>>,
}

impl TextureLayer {
    /// Which paint says where it lies; none for one that is out of range.
    pub fn slot(&self) -> Option<u8> {
        let slot = self.says.get("slot")?.as_u64()?;
        (slot < PaintKind::TEXTURES as u64).then_some(slot as u8)
    }
}

/// The entries to write: each part's own by the object's and the part's
/// place, and all of them.
#[derive(Default)]
pub(crate) struct Files {
    pub names: HashMap<(usize, usize), String>,
    pub entries: Vec<(String, Arc<Vec<u8>>)>,
}

fn read(json: &[u8], files: &[KeptFile]) -> Option<Textures> {
    let Ok(Value::Object(mut root)) = serde_json::from_slice(json) else {
        return None;
    };
    let options = match root.remove("options") {
        Some(Value::Object(options)) => options,
        _ => Map::new(),
    };
    let Some(Value::Array(layers)) = root.remove("layers") else {
        return None;
    };
    let mut seen = [false; PaintKind::TEXTURES];
    let layers = (layers.into_iter())
        .filter_map(|layer| {
            let Value::Object(says) = layer else {
                return None;
            };
            let image = (says.get(IMAGE).and_then(Value::as_str))
                .and_then(|name| files.iter().find(|file| file.name == name))
                .map(|file| file.bytes.clone());
            let layer = TextureLayer { says, image };
            // One layer for each paint: the first there is.
            let slot = usize::from(layer.slot()?);
            (!std::mem::replace(&mut seen[slot], true)).then_some(layer)
        })
        .collect();
    Some(Textures { options, layers })
}

/// Gives each part the layers its metadata names, taking their entries off
/// those kept as they were. What cannot be read stays with the file as it
/// is; the paint is there either way.
pub(crate) fn attach(objects: &mut [Object], files: &mut Vec<KeptFile>) {
    let mut used: Vec<String> = Vec::new();
    for part in objects.iter_mut().flat_map(|object| &mut object.parts) {
        let Some(own) = &mut part.kept else { continue };
        let Some(name) = Entry::value_of(&own.entries, KEY).map(str::to_owned) else {
            continue;
        };
        let file = files.iter().find(|file| file.name == name);
        let Some(textures) = file.and_then(|file| read(&file.bytes, files)) else {
            continue;
        };
        used.push(name);
        for layer in &textures.layers {
            let image = layer.says.get(IMAGE).and_then(Value::as_str);
            used.extend(image.filter(|_| layer.image.is_some()).map(str::to_owned));
        }
        let own = Arc::make_mut(own);
        own.entries.retain(|entry| entry.key() != Some(KEY));
        own.textures = Some(Arc::new(textures));
    }
    files.retain(|file| !file.name.starts_with(DIR) || !used.contains(&file.name));
}

/// The entries of a project's layers, under names not `taken`.
pub(crate) fn files(project: &Project, taken: &[String]) -> Files {
    let mut number = 0;
    let mut out = Files::default();
    for (at, object) in project.objects.iter().enumerate() {
        for (part_at, part) in object.parts.iter().enumerate() {
            let Some(textures) = part.textures().filter(|own| !own.layers.is_empty()) else {
                continue;
            };
            let stem = loop {
                number += 1;
                let stem = format!("{DIR}{number}");
                if !taken.iter().any(|name| name.starts_with(&stem)) {
                    break stem;
                }
            };
            let layers: Vec<Value> = (textures.layers.iter())
                .map(|layer| {
                    let mut says = layer.says.clone();
                    let mut entry = String::new();
                    if let (Some(image), Some(slot)) = (&layer.image, layer.slot()) {
                        // What it is and not what it was called.
                        let kind = match image.starts_with(&[0xff, 0xd8]) {
                            true => "jpg",
                            false => "png",
                        };
                        entry = format!("{stem}_{slot}.{kind}");
                        out.entries.push((entry.clone(), image.clone()));
                    }
                    says.insert(IMAGE.into(), entry.into());
                    Value::Object(says)
                })
                .collect();
            let json = serde_json::json!({
                "version": 1,
                "options": textures.options,
                "layers": layers,
            });
            let name = format!("{stem}.json");
            (out.entries).push((name.clone(), Arc::new(json.to_string().into_bytes())));
            out.names.insert((at, part_at), name);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layer(slot: u64, image: Option<&str>) -> Value {
        serde_json::json!({
            "slot": slot, "depth_mm": 0.4, "island_groups": [1, 2],
            "path_in_3mf": image.unwrap_or_default(),
        })
    }

    #[test]
    fn layers_are_read_with_their_images_and_a_slot_is_one_layers() {
        let files = [KeptFile {
            name: format!("{DIR}7_0.png"),
            bytes: Arc::new(vec![1, 2, 3]),
            carry: crate::kept::Carry::AsIs,
        }];
        let json = serde_json::json!({
            "options": { "v2_refine_mm": 0.2 },
            "layers": [
                layer(0, Some("Metadata/texture_displacement/7_0.png")),
                layer(3, Some("../elsewhere.png")),
                layer(3, None),
                layer(8, None),
                "not a layer",
            ],
        });
        let read = read(json.to_string().as_bytes(), &files).unwrap();
        let slots: Vec<_> = read.layers.iter().map(|l| l.slot().unwrap()).collect();
        assert_eq!(slots, [0, 3]);
        assert_eq!(read.layers[0].image.as_deref(), Some(&vec![1, 2, 3]));
        assert_eq!(read.layers[1].image, None);
        // What is not read here is there still.
        assert_eq!(read.layers[0].says["island_groups"][1], 2);
        assert_eq!(read.options["v2_refine_mm"], 0.2);
    }

    #[test]
    fn what_is_not_what_it_should_be_is_not_read() {
        for json in ["", "[]", "{}", "{\"layers\": 1}", "{\"layers\": [", "null"] {
            assert_eq!(read(json.as_bytes(), &[]), None, "{json}");
        }
    }
}
