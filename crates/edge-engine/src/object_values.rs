//! What the plate's objects set in their filaments' place (`obj_*`,
//! `edge_config::object_own`), and what of it is not used
//! (GCode/ObjectFilamentOverrides.cpp `object_filament_override_notices`).

use std::collections::BTreeSet;

use edge_config::object_own::{chosen, cooling, is_for, is_one};
use edge_config::{ConfigError, Settings};

use crate::Names;

/// An object of a plate where one at least has values of its own.
pub(crate) struct Valued {
    pub(crate) name: String,
    /// Its settings over the plate's.
    pub(crate) settings: Settings,
    /// The filaments, from 1, that print something of it: its parts, its
    /// supports where theirs is set, and its brim (Print.cpp
    /// `object_filaments_for_temperature`).
    pub(crate) filaments: BTreeSet<usize>,
}

/// The plate's objects where one of them sets something of the kind, or has
/// it from the plate; none otherwise. `parts` gives the filaments the object at a place prints
/// in, without its supports.
pub(crate) fn valued(
    plate: &Settings,
    objects: &[(String, Option<&crate::OwnObject>)],
    parts: impl Fn(usize) -> Vec<usize>,
) -> Result<Vec<Valued>, ConfigError> {
    let asks = |settings: &Settings| {
        !chosen(settings).is_empty() || edge_config::object_own::degrees(settings) != 0
    };
    let sets = |own: &crate::OwnObject| own.settings.iter().any(|(key, _)| is_one(key));
    if !asks(plate) && !objects.iter().any(|(_, own)| own.is_some_and(sets)) {
        return Ok(Vec::new());
    }
    let mut all = Vec::new();
    for (at, (name, own)) in objects.iter().enumerate() {
        let theirs = own.map_or(&[][..], |own| &own.settings[..]);
        let settings = crate::regions::laid_over(plate, theirs.iter().map(|(k, v)| (k, v)));
        let mut filaments: BTreeSet<usize> = parts(at).into_iter().collect();
        let mut named = |key: &str| -> Result<(), ConfigError> {
            let filament = settings.integer(key)?.unwrap_or(0);
            filaments.extend(usize::try_from(filament).ok().filter(|own| *own > 0));
            Ok(())
        };
        if settings.flag("enable_support")? == Some(true)
            || settings.integer("enforce_support_layers")?.unwrap_or(0) > 0
            || settings.integer("raft_layers")?.unwrap_or(0) > 0
        {
            named("support_filament")?;
            named("support_interface_filament")?;
        }
        if settings.text("brim_type") != Some("no_brim") {
            named("brim_filament_id")?;
        }
        all.push(Valued {
            name: name.clone(),
            settings,
            filaments,
        });
    }
    Ok(all)
}

/// What of their values is not used, and why. `even` where every layer is
/// brought to one time.
pub(crate) fn notes(
    objects: &[Valued],
    even: bool,
    names: Names<'_>,
) -> Result<Vec<String>, ConfigError> {
    let mut found: Vec<(&str, String)> = Vec::new();
    for object in objects {
        let own = chosen(&object.settings);
        let sets = |key: &str| own.iter().find(|(theirs, _)| *theirs == key);
        if let Some((_, advance)) = sets("obj_pressure_advance") {
            for filament in &object.filaments {
                let settings = &object.settings;
                let switches = settings.texts("enable_pressure_advance").unwrap_or(&[]);
                let on = (switches.get(filament - 1).or(switches.first()))
                    .is_some_and(|own| matches!(own.trim(), "1" | "true"));
                if is_for(settings, filament - 1) && !on {
                    found.push((
                        &object.name,
                        format!(
                            "pressure advance {advance} is not used with filament {}, which keeps \
                             pressure advance off",
                            names.of(*filament)
                        ),
                    ));
                }
            }
        }
        let retracts = [
            "obj_retraction_length",
            "obj_retraction_speed",
            "obj_deretraction_speed",
        ];
        if object.settings.flag("use_firmware_retraction")? == Some(true)
            && retracts.iter().any(|key| sets(key).is_some())
        {
            found.push((
                &object.name,
                "the retraction length and speeds are not used: the printer uses firmware \
                 retraction"
                    .to_owned(),
            ));
        }
        if even && !cooling(&object.settings)[1].is_empty() {
            found.push((
                &object.name,
                "the values for slowing down for the layer time are not used while \
                 consistent_layer_time is on"
                    .to_owned(),
            ));
        }
    }
    Ok(said(found))
}

/// The same of several objects said once.
pub(crate) fn said(found: Vec<(&str, String)>) -> Vec<String> {
    let mut all: Vec<(String, Vec<&str>)> = Vec::new();
    for (object, what) in found {
        match all.iter_mut().find(|(theirs, _)| *theirs == what) {
            Some((_, objects)) => objects.push(object),
            None => all.push((what, vec![object])),
        }
    }
    (all.into_iter())
        .map(|(what, objects)| match objects.as_slice() {
            [one] => format!("object \"{one}\": {what}"),
            several => format!("{} objects: {what}", several.len()),
        })
        .collect()
}
