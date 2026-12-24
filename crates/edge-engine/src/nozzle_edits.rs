//! What a project changes of single nozzles' processes
//! (`nozzle_process_edits`; NozzleProcess.cpp `parse_nozzle_process_edits`,
//! `serialize_nozzle_process_edits`, `nozzle_process_diff`).
//!
//! A nozzle prints with a process made for it or with the plate's
//! (`crate::nozzle_process`), and single settings of that can be another
//! for this nozzle alone: the ones a nozzle can have of its own
//! ([`is_nozzles_own`]: speeds, accelerations and jerk, line widths, and
//! what a region has: walls, infill, shells, ironing...). The others (layer
//! height, supports, prime tower...) are the whole plate's.
//!
//! A project keeps an entry for each changed nozzle, its name on the first
//! line ("T2", a rack size "T2:0.6") and "key = value" on each after it.

use std::collections::BTreeMap;

use edge_config::{Settings, Value};

/// The changed settings of each nozzle, by its name ("T2").
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NozzleEdits {
    nozzles: BTreeMap<String, Settings>,
    /// What an entry holds that is no nozzle's own: nozzle and setting.
    /// Left out, as the reference leaves it out.
    pub(crate) others: Vec<(String, String)>,
}

/// Where the project has them.
pub const KEY: &str = "nozzle_process_edits";

/// Whether a process setting can be one nozzle's own rather than the whole
/// plate's (NozzleProcess.cpp `is_per_tool_process_option`).
pub fn is_nozzles_own(key: &str) -> bool {
    crate::nozzle_process::per_tool(key)
}

/// The name of a printer's nozzle, from 0 (NozzleProcess.cpp
/// `nozzle_tool_id`).
pub fn nozzle_id(nozzle: usize) -> String {
    format!("T{}", nozzle + 1)
}

/// The nozzle a name is of, from 0; none for a rack size's or slot's.
fn nozzle_of(id: &str) -> Option<usize> {
    id.strip_prefix('T')?.parse::<usize>().ok()?.checked_sub(1)
}

/// A value read from an entry, in the shape the setting has.
fn read(key: &str, text: &str) -> Value {
    let list = crate::nozzle_process::PER_NOZZLE_KEYS.contains(&key)
        || matches!(
            edge_config::reference_defaults().get(key),
            Some(Value::Many(_))
        );
    if !list {
        return Value::One(edge_config::unescaped(text));
    }
    match edge_config::deserialized(text) {
        Value::Many(items) => Value::Many(items),
        // One entry, or words between commas.
        Value::One(one) => Value::Many(one.split(',').map(|item| item.trim().to_owned()).collect()),
    }
}

impl NozzleEdits {
    /// The ones in a project's settings.
    pub fn of(settings: &Settings) -> Self {
        Self::read(settings.texts(KEY).unwrap_or_default())
    }

    /// The ones in the entries a project holds.
    pub fn read(entries: &[String]) -> Self {
        let mut edits = Self::default();
        for entry in entries {
            let mut lines = entry.lines();
            let id = lines.next().unwrap_or_default().trim();
            if id.is_empty() {
                continue;
            }
            let mut own = Settings::default();
            for line in lines {
                let Some((key, value)) = line.split_once(" = ") else {
                    continue;
                };
                let key = key.trim();
                if is_nozzles_own(key) {
                    own.insert(key, read(key, value));
                } else if !key.is_empty() {
                    edits.others.push((id.to_owned(), key.to_owned()));
                }
            }
            edits
                .nozzles
                .entry(id.to_owned())
                .or_default()
                .overlay(&own);
        }
        edits.nozzles.retain(|_, own| own.iter().next().is_some());
        edits
    }

    /// As a project holds them: a nozzle's settings in the order of their
    /// names, and no entry for a nozzle without any.
    pub fn stored(&self) -> Vec<String> {
        (self.nozzles.iter())
            .map(|(id, own)| {
                let mut lines: Vec<String> = (own.iter())
                    .map(|(key, value)| format!("{key} = {}", edge_config::serialized(key, value)))
                    .collect();
                lines.sort();
                lines.insert(0, id.clone());
                lines.join("\n")
            })
            .collect()
    }

    /// What is changed for a nozzle.
    pub fn get(&self, id: &str) -> Option<&Settings> {
        self.nozzles.get(id)
    }

    /// Changes for a nozzle, in place of the ones it had; none to have none.
    pub fn put(&mut self, id: &str, own: Settings) {
        if own.iter().next().is_none() {
            self.nozzles.remove(id);
        } else {
            self.nozzles.insert(id.to_owned(), own);
        }
    }

    /// Lays other changes over these, setting by setting.
    pub fn overlay(&mut self, over: &Self) {
        for (id, changes) in &over.nozzles {
            self.nozzles.entry(id.clone()).or_default().overlay(changes);
        }
    }

    pub fn is_empty(&self) -> bool {
        self.nozzles.is_empty()
    }

    /// The nozzles with changes, by name.
    pub fn ids(&self) -> impl Iterator<Item = &str> {
        self.nozzles.keys().map(String::as_str)
    }

    /// Whether one of a printer's first `count` nozzles has changes.
    pub(crate) fn on_a_nozzle(&self, count: usize) -> bool {
        self.ids()
            .filter_map(nozzle_of)
            .any(|nozzle| nozzle < count)
    }

    /// Leaves out the changes of nozzles a printer with `count` of them does
    /// not have (PresetBundle.cpp `prune_nozzle_processes`). A rack size's
    /// stay with their side.
    pub fn keep_to(&mut self, count: usize) {
        self.nozzles.retain(|id, _| {
            let side = id.split([':', '.']).next().unwrap_or_default();
            nozzle_of(side).is_some_and(|nozzle| nozzle < count)
        });
    }
}

/// The settings a nozzle can have of its own that `edited` has otherwise
/// than `base` (NozzleProcess.cpp `nozzle_process_diff`).
pub fn nozzle_difference(edited: &Settings, base: &Settings) -> Settings {
    let mut own = Settings::default();
    for (key, value) in edited.iter() {
        if is_nozzles_own(key)
            && base
                .get(key)
                .is_none_or(|base| !crate::nozzle_process::same(value, base))
        {
            own.insert(key, value.clone());
        }
    }
    own
}

#[cfg(test)]
mod tests {
    use super::*;

    /// NozzleProcess.cpp's form: names sorted, the plate's settings left out.
    #[test]
    fn entries_are_read_and_written_as_the_reference_has_them() {
        let entries = [
            "T2\nwall_loops = 4\nouter_wall_speed = 60,120\nouter_wall_line_width = 110%\nlayer_height = 0.3"
                .to_owned(),
            "T1:0.6\nsparse_infill_pattern = gyroid\n".to_owned(),
            "T4\n".to_owned(),
        ];
        let edits = NozzleEdits::read(&entries);
        let own = edits.get("T2").unwrap();
        assert_eq!(own.texts("outer_wall_speed").unwrap(), ["60", "120"]);
        assert_eq!(own.text("wall_loops"), Some("4"));
        assert_eq!(edits.others, [("T2".to_owned(), "layer_height".to_owned())]);
        assert_eq!(
            edits.stored(),
            [
                "T1:0.6\nsparse_infill_pattern = gyroid",
                "T2\nouter_wall_line_width = 110%\nouter_wall_speed = 60,120\nwall_loops = 4",
            ]
        );
        assert!(edits.on_a_nozzle(2) && !edits.on_a_nozzle(1));
        let mut fewer = edits.clone();
        fewer.keep_to(1);
        assert_eq!(fewer.ids().collect::<Vec<_>>(), ["T1:0.6"]);
        // One number of a list stays a list.
        let one = NozzleEdits::read(&["T1\nouter_wall_speed = 60".to_owned()]);
        assert_eq!(
            one.get("T1").unwrap().texts("outer_wall_speed").unwrap(),
            ["60"]
        );
        assert!(matches!(
            one.get("T1").unwrap().get("outer_wall_speed"),
            Some(Value::Many(_))
        ));
    }

    #[test]
    fn only_what_differs_is_a_nozzles_change() {
        let settings = |entries: &[(&str, &str)]| {
            let mut settings = Settings::default();
            for (key, value) in entries {
                settings.insert(*key, Value::One((*value).to_owned()));
            }
            settings
        };
        let base = settings(&[
            ("wall_loops", "2"),
            ("layer_height", "0.2"),
            ("line_width", "0.42"),
        ]);
        let edited = settings(&[
            ("wall_loops", "3"),
            ("layer_height", "0.3"),
            ("line_width", "0.420"),
        ]);
        let own = nozzle_difference(&edited, &base);
        assert_eq!(
            own.iter().map(|(key, _)| key).collect::<Vec<_>>(),
            ["wall_loops"]
        );
    }
}
