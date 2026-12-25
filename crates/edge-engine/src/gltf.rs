//! Opening glTF files (`Format/GLTF.cpp` `load_gltf`): everything the scene
//! draws is one object, with a part for each primitive.

use std::path::Path;
use std::sync::Arc;

use edge_3mf::{Part, PartKept, PartKind};
use edge_mesh::Transform;

use crate::Failure;
use crate::load::{Opened, one_object};

/// Whether a file is a glTF file by its name.
pub fn is_gltf(path: &Path) -> bool {
    (path.extension())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("glb") || ext.eq_ignore_ascii_case("gltf"))
}

pub(crate) fn open_gltf(path: &Path) -> Result<Opened, Failure> {
    let scene =
        edge_mesh::gltf::load(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let parts = (scene.pieces.into_iter())
        .map(|piece| Part {
            name: Some(piece.name),
            kind: PartKind::Normal,
            filament: 1,
            own_filament: None,
            mesh: Arc::new(piece.mesh),
            paint: None,
            seam: None,
            transform: Transform::IDENTITY,
            decoration: false,
            text: None,
            kept: (piece.look)
                .map(|look| Arc::new(PartKept::default().with_look(Some(Arc::new(look))))),
            svg: None,
        })
        .collect();
    let name = (scene.name).or_else(|| Some(path.file_stem()?.to_string_lossy().into_owned()));
    Ok(one_object(path, name, parts, Vec::new()))
}
