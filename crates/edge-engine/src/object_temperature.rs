//! An object's own change of its filament's nozzle temperature
//! (`obj_nozzle_temperature_delta`; Print.cpp
//! `resolve_object_temperature_deltas`). A heater is slow, so what becomes of
//! it goes by what else the filament prints: the filament's temperature for
//! the plate where all of its objects agree, a copy's own printing object by
//! object, and only where asked for a change inside every layer.

use std::collections::{BTreeMap, BTreeSet};

use edge_config::object_own::{IN_LAYERS, degrees, is_for};
use edge_config::{ConfigError, Settings, Value};

use crate::Names;
use crate::object_values::{Valued, said};

const LISTS: [&str; 2] = ["nozzle_temperature", "nozzle_temperature_initial_layer"];

/// What came of the plate's changes.
#[derive(Clone, Debug, Default)]
pub(crate) struct Applied {
    /// The filaments, from 1, whose temperature a copy sets for its turn.
    by_object: BTreeSet<usize>,
    /// Those changed for the plate: by how much, and what they had before on
    /// the first layer and on the others.
    plate: BTreeMap<usize, (i64, [i64; 2])>,
    /// Whether objects may change it inside a layer.
    inside: bool,
    /// The filaments that keep theirs whatever an object asks.
    kept: BTreeSet<usize>,
    /// What is not used, or not in full, and why.
    pub(crate) notes: Vec<String>,
}

impl Applied {
    /// Whether a filament has another temperature for the whole plate.
    pub(crate) fn changes_the_plate(&self) -> bool {
        !self.plate.is_empty()
    }

    /// What a copy whose settings are `object` prints at, by filament from
    /// 0, on the first layer and on the others, where the copies of the
    /// plate are not alike in it.
    pub(crate) fn of_copy(&self, object: &Settings) -> Vec<(usize, [f64; 2])> {
        (self.by_object.iter())
            .map(|filament| {
                let to = temperatures(object, *filament, change(object, *filament));
                (filament - 1, to.map(|to| to as f64))
            })
            .collect()
    }

    /// What an object whose settings are `object` lays a filament at, from
    /// 0, inside the layers it shares with others: none where that is the
    /// filament's own (GCode.cpp `object_override_wanted_temperature`).
    pub(crate) fn inside(&self, object: &Settings, filament: usize) -> Option<[f64; 2]> {
        let filament = filament + 1;
        let delta = change(object, filament);
        let plate = self.plate.get(&filament);
        let asked = self.inside
            && delta != 0
            && !self.kept.contains(&filament)
            && plate.is_none_or(|(all, _)| *all != delta)
            && matches!(object.text(IN_LAYERS), Some("1" | "true"));
        asked.then(|| {
            // On top of what the filament has itself, whatever the plate's
            // other objects change it by.
            match plate {
                Some((_, own)) => {
                    let range = range(object, filament);
                    own.map(|own| changed(own, delta, range) as f64)
                }
                None => temperatures(object, filament, delta).map(|to| to as f64),
            }
        })
    }
}

/// What `object` changes `filament`'s temperature by, from 1.
fn change(object: &Settings, filament: usize) -> i64 {
    if is_for(object, filament - 1) {
        degrees(object)
    } else {
        0
    }
}

/// `base` changed by `delta`, no further out of the filament's recommended
/// range than it is itself (PrintConfig.cpp `object_nozzle_temperature`).
fn changed(base: i64, delta: i64, (low, high): (i64, i64)) -> i64 {
    if base <= 0 || delta == 0 {
        return base;
    }
    let to = base + delta;
    let to = match delta > 0 {
        true if high > 0 => to.min(high.max(base)),
        false if low > 0 => to.max(low.min(base)),
        _ => to,
    };
    to.max(1)
}

fn whole(settings: &Settings, key: &str, filament: usize) -> i64 {
    let all = settings.texts(key).unwrap_or_default();
    (all.get(filament - 1).or(all.first()))
        .and_then(|value| value.trim().parse().ok())
        .unwrap_or(0)
}

/// The range recommended for `filament`, from 1; 0 for no end.
fn range(settings: &Settings, filament: usize) -> (i64, i64) {
    (
        whole(settings, "nozzle_temperature_range_low", filament),
        whole(settings, "nozzle_temperature_range_high", filament),
    )
}

/// The first layer's temperature of `filament`, from 1, in `settings` and the
/// other layers', changed by `delta`.
fn temperatures(settings: &Settings, filament: usize, delta: i64) -> [i64; 2] {
    let range = range(settings, filament);
    let to = LISTS.map(|key| changed(whole(settings, key, filament), delta, range));
    [to[1], to[0]]
}

/// Settles the plate's changes, and puts those that hold for all a filament
/// prints into `settings`. `by_object` where each copy is printed by itself
/// without a prime tower of the plate's, `even` where every layer is brought
/// to one time, `interface` the filaments whose temperature
/// `support_interface_nozzle_temperature` sets.
pub(crate) fn apply(
    settings: &mut Settings,
    own: &mut BTreeMap<String, String>,
    objects: &[Valued],
    (by_object, even): (bool, bool),
    interface: &BTreeSet<usize>,
    names: Names<'_>,
) -> Result<Applied, ConfigError> {
    let mut users: BTreeMap<usize, Vec<(&Valued, i64)>> = BTreeMap::new();
    for object in objects {
        for filament in &object.filaments {
            let delta = change(&object.settings, *filament);
            users.entry(*filament).or_default().push((object, delta));
        }
    }
    let before = settings.clone();
    let mut applied = Applied {
        inside: !by_object && !even,
        kept: interface.clone(),
        ..Applied::default()
    };
    let mut found: Vec<(&str, String)> = Vec::new();
    for (filament, users) in users {
        if users.iter().all(|(_, delta)| *delta == 0) {
            continue;
        }
        let what = |delta: i64| {
            format!(
                "the nozzle temperature change {delta:+} °C on filament {}",
                names.of(filament)
            )
        };
        let mut used = Vec::new();
        if interface.contains(&filament) {
            for (object, delta) in users.iter().filter(|(_, delta)| *delta != 0) {
                let why = "a support interface temperature is set for the filament";
                found.push((&object.name, format!("{} is not used: {why}", what(*delta))));
            }
        } else if users.iter().all(|(_, delta)| *delta == users[0].1) {
            used.clone_from(&users);
            let to = temperatures(settings, filament, users[0].1);
            let had = temperatures(settings, filament, 0);
            applied.plate.insert(filament, (users[0].1, had));
            for (key, to) in LISTS.into_iter().zip([to[1], to[0]]) {
                let Some(mut all) = settings.texts(key).map(<[String]>::to_vec) else {
                    continue;
                };
                let Some(first) = all.first().cloned() else {
                    continue;
                };
                own.entry(key.to_owned()).or_insert_with(|| all.join(","));
                // One value is every filament's until one has another.
                all.resize(all.len().max(filament), first);
                all[filament - 1] = to.to_string();
                settings.insert(key, Value::Many(all));
            }
        } else if by_object {
            used.clone_from(&users);
            applied.by_object.insert(filament);
        } else {
            for (object, delta) in users.iter().filter(|(_, delta)| *delta != 0) {
                let asked = object.settings.flag(IN_LAYERS)? == Some(true);
                let why = if asked && !even {
                    used.push((*object, *delta));
                    continue;
                } else if asked {
                    "obj_temperature_change_in_layers is off while consistent_layer_time is on"
                } else {
                    "the filament also prints objects with another change on this by-layer plate \
                     (print by object, or turn on obj_temperature_change_in_layers)"
                };
                found.push((&object.name, format!("{} is not used: {why}", what(*delta))));
            }
        }
        // Of the other layers' where that is cut, else of the first's.
        for (object, delta) in used.iter().filter(|(_, delta)| *delta != 0) {
            let [first, other] = temperatures(&before, filament, *delta);
            let got = [(LISTS[0], other), (LISTS[1], first)]
                .map(|(key, to)| (whole(&before, key, filament), to))
                .into_iter()
                .find(|(base, to)| *base > 0 && to - base != *delta);
            if let Some((base, to)) = got {
                let what = what(*delta);
                let by = to - base;
                found.push((
                    &object.name,
                    format!("{what} is limited to {by:+} °C by the filament's recommended range"),
                ));
            }
        }
    }
    applied.notes = said(found);
    Ok(applied)
}
