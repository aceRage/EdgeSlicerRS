//! Opening AMF files (`Format/AMF.cpp` `load_amf`): an object for each place
//! the file puts one at.

use std::path::Path;

use crate::Failure;
use crate::load::{Opened, several_objects};

/// Whether a file is an AMF file by its name, zipped or not (`.zip.amf`).
pub fn is_amf(path: &Path) -> bool {
    (path.extension()).is_some_and(|ext| ext.eq_ignore_ascii_case("amf"))
}

pub(crate) fn open_amf(path: &Path) -> Result<Opened, Failure> {
    let mut amf =
        edge_3mf::load_amf(path).map_err(|error| format!("{}: {error}", path.display()))?;
    // Without a name of its own, the file's (Model.cpp `read_from_file`).
    let stem = path.file_stem().map(|stem| stem.to_string_lossy());
    let stem = stem.map(|stem| match stem.to_ascii_lowercase().ends_with(".zip") {
        true => stem[..stem.len() - 4].to_owned(),
        false => stem.into_owned(),
    });
    for object in &mut amf.objects {
        if object.name.is_none() {
            object.name.clone_from(&stem);
        }
    }
    Ok(several_objects(path, amf.objects, amf.notes))
}
