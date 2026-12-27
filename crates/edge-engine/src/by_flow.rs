//! Filaments shared out while slicing over the nozzles of a Bambu printer
//! whose flows differ (an H2D with one High Flow nozzle and an automatic
//! filament map, an H2C whose rack holds Standard and High Flow nozzles):
//! which flow a filament prints at is known only once the
//! grouping has given it a nozzle.
//!
//! The reference keeps every value for both flows side by side and reads
//! the one wanted as it writes the G-code; it makes `filament_volume_type`
//! anew from the grouping's map before the prime tower is planned
//! (ToolOrdering.cpp `reorder_extruders_for_minimum_flush_volume`,
//! BambuFlowSupport.cpp `apply_filament_volume_types_from_map`). Here a
//! job's settings hold one entry for each filament, so such a job brings
//! them twice, for all its filaments at Standard and all at High Flow, and
//! each filament takes its own entries of one or the other after the
//! grouping. The model is sliced and laid out once, with the Standard ones:
//! nothing before the grouping goes by a filament's flow.

use std::collections::BTreeMap;

use edge_config::{Settings, Value, filaments::is_per_filament};
use edge_gcode::NozzleMap;

/// What such a job's settings are with every filament at High Flow.
#[derive(Clone, Debug)]
pub(crate) struct HighFlow {
    /// Those that are others than at Standard flow, as both were prepared:
    /// what the slice has settled on the way to the grouping (no tower for
    /// a print object by object) is no difference between the flows.
    settings: Settings,
    /// What is to be said only of filaments that do print at it: a preset
    /// without values for it.
    notes: Vec<String>,
}

/// How a remark about one filament's flow begins
/// ([`edge_config::variants::for_filaments`]).
fn about(filament: usize) -> String {
    format!("filament {} is set", filament + 1)
}

impl HighFlow {
    /// `settings` and `remarks` with every filament at High Flow, and with
    /// every one at Standard.
    pub(crate) fn new(
        (settings, remarks): (&Settings, Vec<String>),
        (standard, said): (&Settings, &[String]),
    ) -> Self {
        let mut own = Settings::default();
        for (key, theirs) in settings.iter() {
            if standard.unnoted(key) != Some(theirs) {
                own.insert(key, theirs.clone());
            }
        }
        let notes = (remarks.into_iter())
            .filter(|remark| !said.contains(remark))
            .collect();
        Self {
            settings: own,
            notes,
        }
    }

    /// What changes in the `standard` settings with the grouping's `map`,
    /// to be laid over them and over those of any part of the plate, and
    /// what there is to say of it. None where no filament landed on a High
    /// Flow nozzle.
    pub(crate) fn landed(
        &self,
        standard: &Settings,
        map: &NozzleMap,
    ) -> Option<(Settings, Vec<String>)> {
        let kinds = standard.texts("nozzle_volume_type").unwrap_or_default();
        let high: Vec<bool> = (0..crate::grouping::filament_count(standard))
            .map(|filament| {
                // With a rack the nozzle's own kind, else its extruder's.
                let place = (map.nozzles.get(filament))
                    .and_then(|nozzle| map.rack.get(usize::try_from(*nozzle).ok()?));
                (place.map(|(_, kind)| kind))
                    .or(kinds.get(map.extruder(filament)))
                    .is_some_and(|kind| crate::nozzle_set::is_high_flow(kind))
            })
            .collect();
        if !high.contains(&true) {
            return None;
        }
        let mut changed = Settings::default();
        for (key, theirs) in self.settings.iter() {
            let ours = standard.unnoted(key);
            // What the process says of its flows is one for all of them.
            if !is_per_filament(key) {
                changed.insert(key, theirs.clone());
                continue;
            }
            let entry = |of: Option<&Value>, filament: usize| -> Option<String> {
                match of? {
                    Value::One(text) => Some(text.clone()),
                    // Past a list's end its first is read.
                    Value::Many(all) => all.get(filament).or(all.first()).cloned(),
                }
            };
            let each = (high.iter().enumerate()).map(|(filament, high)| {
                let (first, second) = match high {
                    true => (Some(theirs), ours),
                    false => (ours, Some(theirs)),
                };
                entry(first, filament)
                    .or_else(|| entry(second, filament))
                    .unwrap_or_default()
            });
            changed.insert(key, Value::Many(each.collect()));
        }
        let notes = (self.notes.iter())
            .filter(|note| {
                !note.starts_with("filament ")
                    || (high.iter().enumerate())
                        .any(|(filament, high)| *high && note.starts_with(&about(filament)))
            })
            .cloned()
            .collect();
        Some((changed, notes))
    }
}

/// Puts back what `own` had of the lists it names
/// ([`crate::interface_temperature::apply`] keeps them joined), so that
/// another flow's entries can be laid over them.
pub(crate) fn put_back(settings: &mut Settings, own: &BTreeMap<String, String>) {
    for (key, joined) in own {
        let all = joined.split(',').map(str::to_owned).collect();
        settings.insert(key.as_str(), Value::Many(all));
    }
}
