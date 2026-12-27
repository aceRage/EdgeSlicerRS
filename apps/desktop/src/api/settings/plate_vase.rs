//! A plate's own "Spiral vase" and the settings a vase needs of the
//! objects on it (PartPlate.cpp `set_spiral_vase_mode`,
//! `set_vase_mode_related_object_config`; `add_to_plate`, for an object
//! that comes onto such a plate later).
//!
//! The reference sets nine of the settings its dialog names; "Support fin
//! walls" and "Brim fins" are set here too, which its `Print::validate`
//! refuses with a vase. An object is told of once: the reference's test
//! asks for "Ensure vertical shell thickness" of the object's own, which
//! it never sets, and so tells of the same object each time.

use edge_config::Settings;
use edge_engine::{Bed, Model, ModelObject};
use serde_json::{Value, json};

use super::items::{ItemKind, allowed, laid_over};
use super::needs::{vase_misfits, vase_words};
use crate::api::{Session, i18n::tr};

/// The settings of its own an object needs before it can be a vase.
fn wanting(object: &ModelObject, global: &Settings) -> Vec<(String, Option<String>)> {
    let settled = laid_over(global, &object.settings());
    let keys = allowed(ItemKind::Object);
    (vase_misfits(&settled).into_iter())
        .filter(|(key, _)| keys.iter().any(|known| known == key))
        .map(|(key, value)| (key.to_owned(), Some(value.to_owned())))
        .collect()
}

/// The plate a copy is on makes a vase by a setting of its own.
fn on_a_vase(model: &Model, copy: u64) -> bool {
    (model.plate_of(copy))
        .is_some_and(|plate| model.plates()[plate].settings().spiral_mode == Some(true))
}

/// Gives the objects `chosen` what a vase needs; whether any lacked it.
fn suit(
    model: &mut Model,
    bed: Option<&Bed>,
    global: &Settings,
    chosen: impl Fn(&ModelObject) -> bool,
) -> Result<bool, String> {
    let changes: Vec<_> = (model.objects().iter())
        .filter(|object| chosen(object))
        .map(|object| (object.id(), wanting(object, global)))
        .filter(|(_, changes)| !changes.is_empty())
        .collect();
    for (object, changes) in &changes {
        (model.set_object_settings(bed, *object, changes)).map_err(|error| error.to_string())?;
    }
    Ok(!changes.is_empty())
}

/// The person said yes: the objects on the plate `plate` print as a vase.
pub(crate) fn suit_plate(
    model: &mut Model,
    bed: Option<&Bed>,
    global: &Settings,
    plate: u32,
) -> Result<(), String> {
    let held = model.plates().iter().find(|held| held.id() == plate);
    let copies = held.map(|held| held.copies().to_vec()).unwrap_or_default();
    suit(model, bed, global, |object| {
        (object.copies().iter()).any(|copy| copies.contains(&copy.id()))
    })?;
    Ok(())
}

/// Whether an edit brought a copy onto a plate that makes a vase.
pub(crate) fn brought(was: Option<&Model>, model: &Model) -> bool {
    arrivals(was, model).next().is_some()
}

fn arrivals<'a>(was: Option<&'a Model>, model: &'a Model) -> impl Iterator<Item = u64> + 'a {
    (model.objects().iter())
        .flat_map(ModelObject::copies)
        .map(|copy| copy.id())
        .filter(move |copy| {
            on_a_vase(model, *copy) && !was.is_some_and(|was| on_a_vase(was, *copy))
        })
}

/// Gives the objects an edit brought onto such a plate what a vase needs,
/// and the box that tells of it, which one that was in the project before
/// has.
pub(crate) fn suit_arrivals(
    was: Option<&Model>,
    model: &mut Model,
    bed: Option<&Bed>,
    global: &Settings,
) -> Result<Option<Value>, String> {
    let copies: Vec<u64> = arrivals(was, model).collect();
    let came =
        |object: &ModelObject| (object.copies().iter()).any(|copy| copies.contains(&copy.id()));
    let known = |object: &ModelObject| {
        was.is_some_and(|was| was.objects().iter().any(|held| held.id() == object.id()))
    };
    let tells = suit(model, bed, global, |object| came(object) && known(object))?;
    suit(model, bed, global, came)?;
    Ok(tells.then(|| json!({ "title": tr("Warning"), "text": vase_words(global) })))
}

impl Session {
    /// `plate_vase_asks`: the question before the plate `plate` is made a
    /// vase of its own, or null when it is one or nothing need change.
    pub(crate) fn plate_vase_asks(&self, args: &Value) -> Result<Value, String> {
        let stage = self.stage_of(args)?;
        let plate = args.get("plate").and_then(Value::as_u64);
        let Some(file) = &stage.file else {
            return Ok(Value::Null);
        };
        let global = self.items_global(stage.id)?;
        let held = (file.model.plates().iter())
            .find(|held| Some(u64::from(held.id())) == plate)
            .ok_or("plate was not given")?;
        let already = held.settings().spiral_mode;
        if already.unwrap_or_else(|| global.text("spiral_mode") == Some("1")) {
            return Ok(Value::Null);
        }
        let lacks = (file.model.objects().iter())
            .filter(|object| {
                (object.copies().iter()).any(|copy| held.copies().contains(&copy.id()))
            })
            .any(|object| !wanting(object, &global).is_empty());
        if !lacks {
            return Ok(Value::Null);
        }
        let asks = tr(
            "Change these settings automatically?\nYes - Change these settings and enable spiral mode automatically\nNo  - Give up using spiral mode this time",
        );
        Ok(json!({
            "title": tr("Warning"),
            "text": format!("{}\n\n{asks}", vase_words(&global)),
        }))
    }
}
