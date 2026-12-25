//! Projects from before resin wells had a mode (`resin_well_mode`): a
//! height of `resin_rim_layers` above 0 lowered an object's whole top, and
//! goes on doing so as "Lower the highest tops" (PrintConfig.hpp
//! `keep_legacy_resin_rim`, bbs_3mf.cpp).
//!
//! It is done as the file is read, so that the settings pages, a slice and
//! a file saved again all go by the same.

use std::collections::HashMap;

use edge_config::{Settings, Value};

use crate::{
    kept::{Entry, PartKept},
    model_settings::ByComponent,
};

const MODE: &str = "resin_well_mode";
const HEIGHT: &str = "resin_rim_layers";
/// What the height alone meant.
const LOWERED: &str = "lower_highest";

fn is_set(height: &str) -> bool {
    height.trim().parse::<i64>().is_ok_and(|layers| layers > 0)
}

/// Gives the objects of a project whose settings are `project` the mode
/// their own height stood for, 0 included (it turned the project's off),
/// and says whether the project itself needs it.
pub(crate) fn keep(
    project: &mut Settings,
    objects: &mut HashMap<u32, (Vec<Entry>, ByComponent<PartKept>)>,
) -> bool {
    if project.unnoted(MODE).is_some() {
        return false;
    }
    for (entries, _) in objects.values_mut() {
        let has = |key: &str| entries.iter().rposition(|entry| entry.key() == Some(key));
        let (Some(at), None) = (has(HEIGHT), has(MODE)) else {
            continue;
        };
        let Entry::Meta { value, .. } = &entries[at] else {
            continue;
        };
        let mode = if is_set(value) { LOWERED } else { "off" };
        entries.insert(
            at + 1,
            Entry::Meta {
                key: MODE.to_owned(),
                value: mode.to_owned(),
            },
        );
    }
    let lowered = project.unnoted(HEIGHT).is_some_and(|value| match value {
        Value::One(height) => is_set(height),
        Value::Many(heights) => heights.first().is_some_and(|height| is_set(height)),
    });
    if lowered {
        project.insert(MODE, Value::One(LOWERED.to_owned()));
    }
    lowered
}
