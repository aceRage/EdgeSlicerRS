//! An object of one part prints in the object's filament.
//!
//! The object list shows such a part as its object, so a filament stored on
//! the part itself is one nobody sees: what is left of an object that lost
//! its other parts, say. The reference takes it away as it reads a project,
//! and moves the filaments the part names for its walls, fills and surfaces
//! to the object, "or the hidden part value wins over every edit the user
//! makes on the object" (bbs_3mf.cpp `_load_model_from_file`, Model.cpp
//! `hoist_sole_part_feature_filaments`). So does this engine; and as such a
//! file would lose a filament that does print here (a part cut from an
//! object of several keeps its own), that one is given to the object before
//! it is written.

use std::sync::Arc;

use edge_3mf::{Object, PartKind, Project};
use edge_config::{Settings, Value};

/// The settings that name a filament for a part of the print, and whether 0
/// is "as the object has it" rather than a choice of its own.
const FEATURES: [(&str, bool); 7] = [
    ("wall_filament", true),
    ("outer_wall_filament", false),
    ("sparse_infill_filament", true),
    ("solid_infill_filament", true),
    ("top_surface_filament", false),
    ("bottom_surface_filament", false),
    ("ironing_filament", false),
];

/// How many filaments are loaded, by their colours as the reference counts
/// them here; a number past them is a mixed filament's.
fn loaded(settings: Option<&Settings>) -> usize {
    match settings.and_then(|settings| settings.get("filament_colour")) {
        Some(Value::Many(colours)) => colours.len(),
        Some(Value::One(colour)) if !colour.is_empty() => 1,
        _ => 0,
    }
}

/// Moves the filaments the lone part of `object` names for its features to
/// the object. One of a mixed filament stays, as there: the image fill tool
/// holds on to it. `own`: whether the part has a filament of its own, under
/// which "default" is a choice (`keep_object_feature_filaments`).
fn features_to_object(object: &mut Object, own: bool, loaded: usize) {
    let [part] = object.parts.as_mut_slice() else {
        return;
    };
    let Some(mut kept) = part.kept.as_deref().cloned() else {
        return;
    };
    if part.kind != PartKind::Normal || loaded == 0 {
        return;
    }
    let mut changed = false;
    for (key, value) in part.settings() {
        let Some((_, follows)) = FEATURES.iter().find(|(name, _)| *name == key) else {
            continue;
        };
        let Some(filament) = (value.trim().parse::<i64>().ok()).filter(|n| *n <= loaded as i64)
        else {
            continue;
        };
        if filament != 0 || own || !follows {
            let of_object = object.kept.as_deref().cloned().unwrap_or_default();
            object.kept = Some(Arc::new(of_object.with_setting(&key, &value)));
        }
        kept = kept.without_setting(&key);
        changed = true;
    }
    if changed {
        part.kept = Some(Arc::new(kept));
    }
}

/// As the reference reads a project.
pub(crate) fn read(project: &mut Project) {
    let loaded = loaded(project.settings.as_ref());
    for object in &mut project.objects {
        if let [part] = object.parts.as_mut_slice() {
            part.own_filament = None;
            part.filament = object.filament.unwrap_or(1);
            features_to_object(object, false, loaded);
        }
    }
}

/// So that a project written here is read as it prints here.
pub(crate) fn to_write(object: &mut Object, settings: Option<&Settings>) {
    if let [part] = object.parts.as_mut_slice()
        && let Some(own) = part.own_filament.take()
    {
        part.filament = own;
        object.filament = Some(own);
        features_to_object(object, true, loaded(settings));
    }
}
