//! The names a choice setting may have.
//!
//! `reference_names.txt` is what the reference reads each of them by
//! (PrintConfig.cpp `s_keys_map_*`; tools/make_names.py). Names of older
//! versions and of other slicers are not among them: they are today's by
//! the time a file is read ([`crate::renamed`], [`Settings::from_json`]).

use std::collections::BTreeMap;
use std::sync::OnceLock;

use crate::{Settings, Value, reference_defaults};

/// What one choice setting's values may be.
#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    pub names: Vec<&'static str>,
    /// Whether it holds a choice for each filament or nozzle.
    pub list: bool,
    /// Whether an entry may be left to the printer's own ("nil").
    pub nil: bool,
}

/// A choice by a name its setting does not have.
#[derive(Clone, Debug, PartialEq)]
pub struct UnknownName {
    pub key: String,
    /// The first such name, as its file has it.
    pub name: String,
    /// What the reference has instead: the setting's default, for the whole
    /// of a list. None for what a filament sets over its printer, which is
    /// left to the printer.
    pub instead: Option<String>,
}

impl Choice {
    /// The first entry of `value` that is none of the names. The reference
    /// takes a name to the letter, a list's entries with the blanks around
    /// them off (Config.hpp `ConfigOptionEnumGeneric::deserialize`,
    /// `ConfigOptionEnumsGenericTempl::deserialize`). Nothing at all is no
    /// name, and asks for nothing.
    fn unknown<'v>(&self, value: &'v Value) -> Option<&'v str> {
        let entries: Vec<&str> = match value {
            Value::One(text) if self.list => text.split(',').map(str::trim).collect(),
            Value::One(text) => vec![text],
            Value::Many(texts) => texts.iter().map(|text| text.trim()).collect(),
        };
        (entries.into_iter()).find(|entry| {
            !entry.trim().is_empty()
                && !(self.list && *entry == "nil")
                && !self.names.contains(entry)
        })
    }
}

fn choices() -> &'static BTreeMap<&'static str, Choice> {
    static CHOICES: OnceLock<BTreeMap<&'static str, Choice>> = OnceLock::new();
    CHOICES.get_or_init(|| {
        (include_str!("reference_names.txt").lines())
            .filter(|line| !line.starts_with('#'))
            .filter_map(|line| {
                let (key, rest) = line.split_once(' ')?;
                let (kind, names) = rest.split_once(' ')?;
                let choice = Choice {
                    names: names.split('|').collect(),
                    list: kind.starts_with("list"),
                    nil: kind.ends_with('?'),
                };
                Some((key, choice))
            })
            .collect()
    })
}

/// What `key` may be; none where it is no choice, or no slice goes by it.
pub fn choice_of(key: &str) -> Option<&'static Choice> {
    choices().get(key)
}

/// `value` as `key`'s, where it has a name the setting does not.
pub fn unknown_name(key: &str, value: &Value) -> Option<UnknownName> {
    let choice = choice_of(key)?;
    Some(UnknownName {
        key: key.to_owned(),
        name: choice.unknown(value)?.to_owned(),
        instead: (reference_defaults().texts(key).filter(|_| !choice.nil))
            .and_then(|default| default.first().cloned()),
    })
}

impl Settings {
    /// Gives every choice by a name its setting does not have the
    /// setting's default, and says which they were. The reference does so
    /// as it reads a file, whichever it is, and goes on (Config.cpp
    /// `set_deserialize_raw`, `ForwardCompatibilitySubstitutionRule`): its
    /// command line lists them in its log ("Found legacy configuration
    /// values, substituted when loading"), its window in a dialog ("some
    /// values were not recognized").
    ///
    /// What a filament sets over its printer is left to the printer. The
    /// reference has the default of the printer's setting there, so a name
    /// it does not know turns the printer's own choice off.
    ///
    /// What `skip` names is left as it is.
    pub fn settle_names(&mut self, skip: impl Fn(&str) -> bool) -> Vec<UnknownName> {
        let found: Vec<UnknownName> = (self.iter())
            .filter(|(key, _)| !skip(key))
            .filter_map(|(key, value)| unknown_name(key, value))
            .collect();
        for unknown in &found {
            let as_long = |text: &str| match self.unnoted(&unknown.key) {
                // A list stays as long as it was.
                Some(Value::Many(held)) if held.len() > 1 => {
                    Value::Many(vec![text.to_owned(); held.len()])
                }
                Some(Value::Many(_)) => Value::Many(vec![text.to_owned()]),
                _ => Value::One(text.to_owned()),
            };
            let value = as_long(unknown.instead.as_deref().unwrap_or("nil"));
            self.insert(unknown.key.clone(), value);
        }
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(text: &str) -> Value {
        Value::One(text.to_owned())
    }

    fn many(texts: &[&str]) -> Value {
        Value::Many(texts.iter().map(|&text| text.to_owned()).collect())
    }

    #[test]
    fn every_default_has_a_name_of_its_own_setting() {
        assert!(choices().len() > 90, "{}", choices().len());
        for (key, choice) in choices() {
            let default = reference_defaults().get(key);
            // What a filament sets over its printer has none of its own.
            assert_eq!(default.is_none(), choice.nil, "{key}");
            if let Some(default) = default {
                assert_eq!(choice.unknown(default), None, "{key}");
                assert_eq!(unknown_name(key, default), None);
            }
        }
    }

    #[test]
    fn names_are_taken_to_the_letter() {
        let unknown = |key: &str, value: &Value| unknown_name(key, value).map(|it| it.name);
        assert_eq!(unknown("support_type", &one("tree(auto)")), None);
        for name in ["tree", "Tree(auto)", " tree(auto)"] {
            let found = unknown("support_type", &one(name));
            assert_eq!(found.as_deref(), Some(name));
        }
        // Nothing asks for nothing, and what is no choice is not looked at.
        assert_eq!(unknown("support_type", &one("")), None);
        assert_eq!(unknown("printer_model", &one("anything")), None);
        assert_eq!(unknown("overhang_fan_threshold", &one("95%, 0%")), None);
        let found = unknown("z_hop_types", &many(&["Auto Lift", "Round Lift"]));
        assert_eq!(found.as_deref(), Some("Round Lift"));
        let filaments = many(&["nil", " Spiral Lift"]);
        assert_eq!(unknown("filament_z_hop_types", &filaments), None);
    }

    #[test]
    fn what_is_not_known_is_the_default() {
        let mut settings = Settings::default();
        settings.insert("support_type", one("hybrid"));
        settings.insert("seam_position", one("back"));
        settings.insert("brim_type", one("round"));
        settings.insert("z_hop_types", many(&["Auto Lift", "Round Lift"]));
        settings.insert("filament_z_hop_types", many(&["Round Lift"]));
        let found = settings.settle_names(|key| key == "brim_type");
        let said: Vec<(&str, &str, Option<&str>)> = (found.iter())
            .map(|it| (&*it.key, &*it.name, it.instead.as_deref()))
            .collect();
        let expected = [
            ("filament_z_hop_types", "Round Lift", None),
            ("support_type", "hybrid", Some("normal(auto)")),
            ("z_hop_types", "Round Lift", Some("Slope Lift")),
        ];
        assert_eq!(said, expected);
        assert_eq!(settings.get("support_type"), Some(&one("normal(auto)")));
        assert_eq!(settings.get("seam_position"), Some(&one("back")));
        // The whole list, as the reference has it.
        let lifts = many(&["Slope Lift", "Slope Lift"]);
        assert_eq!(settings.get("z_hop_types"), Some(&lifts));
        let own = many(&["nil"]);
        assert_eq!(settings.get("filament_z_hop_types"), Some(&own));
        assert_eq!(settings.get("brim_type"), Some(&one("round")));
        assert_eq!(settings.settle_names(|_| false).len(), 1);
    }
}
