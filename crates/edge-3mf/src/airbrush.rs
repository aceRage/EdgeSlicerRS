//! What is sprayed on a part with the Airbrush, in a project file: an entry
//! `Metadata/airbrush/field_N.bin` for each part that has one, named by the
//! part's metadata (bbs_3mf.cpp `AIRBRUSH_DIR`, `AIRBRUSH_FIELD_FILE_KEY`).

use std::{collections::HashMap, sync::Arc};

use edge_mesh::airbrush::Field;

use crate::{
    Object, Project,
    kept::{Entry, KeptFile, MeshOf, is_setting},
};

/// The part's metadata that names its entry.
pub(crate) const KEY: &str = "airbrush_field_file";
const DIR: &str = "Metadata/airbrush/";

/// Entries to write, by the object's and the part's place.
pub(crate) type Files = HashMap<(usize, usize), (String, Vec<u8>)>;

/// Gives each part the field its metadata names, taking the entry off
/// those kept as they were. One that cannot be read (damaged, or of a
/// newer kind) stays with the file as it is; the reference drops it.
pub(crate) fn attach(objects: &mut [Object], files: &mut Vec<KeptFile>) {
    let mut read: HashMap<String, Option<Field>> = HashMap::new();
    for part in objects.iter_mut().flat_map(|object| &mut object.parts) {
        let Some(own) = &mut part.kept else { continue };
        let Some(name) = Entry::value_of(&own.entries, KEY).map(str::to_owned) else {
            continue;
        };
        let field = read.entry(name.clone()).or_insert_with(|| {
            let file = files.iter().find(|file| file.name == name)?;
            Field::from_bytes(&file.bytes)
        });
        let Some(mut field) = field.clone() else {
            continue;
        };
        field.attach(&part.mesh);
        let own = Arc::make_mut(own);
        own.entries.retain(|entry| entry.key() != Some(KEY));
        own.airbrush = Some((MeshOf(part.mesh.clone()), Arc::new(field)));
    }
    files.retain(|file| !read.get(&file.name).is_some_and(Option::is_some));
}

/// The entries of a project's fields, under names not `taken`.
pub(crate) fn files(project: &Project, taken: &[String]) -> Files {
    let mut number = 0;
    let mut out = Files::new();
    for (at, object) in project.objects.iter().enumerate() {
        for (part_at, part) in object.parts.iter().enumerate() {
            let Some(field) = part.airbrush() else {
                continue;
            };
            let name = loop {
                number += 1;
                let name = format!("{DIR}field_{number}.bin");
                if !taken.contains(&name) {
                    break name;
                }
            };
            out.insert((at, part_at), (name, field.to_bytes()));
        }
    }
    out
}

/// Names a part's entry under `key` among its metadata, before its settings.
pub(crate) fn name_in(entries: &mut Vec<Entry>, key: &str, name: &str) {
    let at = (entries.iter())
        .position(|entry| entry.key().is_none_or(is_setting))
        .unwrap_or(entries.len());
    entries.insert(
        at,
        Entry::Meta {
            key: key.into(),
            value: name.into(),
        },
    );
}
