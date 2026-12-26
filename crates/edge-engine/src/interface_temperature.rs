//! `support_interface_nozzle_temperature`: what a filament that prints
//! nothing but support is printed at, on every layer, the first too
//! (Print.cpp `resolve_support_interface_temperatures`,
//! `apply_support_interface_temperatures`). It becomes the filament's own
//! temperature for the plate, so that the tower, the tool changes and the
//! file's placeholders all go by the one.

use std::collections::{BTreeMap, BTreeSet};

use edge_config::{ConfigError, Settings, Value};

use crate::Names;
use crate::warnings::Warning;

/// One object's wish, read from its own settings over the plate's.
struct Asked {
    object: String,
    /// The filament of its dense layers, from 1; 0 for any.
    filament: usize,
    temperature: i64,
    /// `support_filament_matching`: the filament is picked wall by wall.
    matching: bool,
}

/// What came of it.
pub(crate) struct Applied {
    /// The filaments' own temperatures of the lists that were changed:
    /// those the file's settings still name.
    pub(crate) own: BTreeMap<String, String>,
    /// The filaments, from 1, that print at one asked for.
    pub(crate) filaments: BTreeSet<usize>,
    /// Temperatures not used, and why.
    pub(crate) notes: Vec<String>,
    /// Those used that are not recommended for their filament.
    pub(crate) warnings: Vec<Warning>,
}

/// Puts the temperatures asked for into `settings`, and says which are not
/// used and why, as the reference warns of them. `objects` are the plate's
/// objects by name with what each sets, `model` the filaments, from 1, that
/// print part of a model.
pub(crate) fn apply(
    settings: &mut Settings,
    objects: &[(String, Option<&crate::OwnObject>)],
    model: &BTreeSet<usize>,
    names: Names,
) -> Result<Applied, ConfigError> {
    let mut asked = Vec::new();
    for (name, own) in objects {
        let theirs;
        let set = match own {
            Some(own) => {
                let pairs = own.settings.iter().map(|(key, value)| (key, value));
                theirs = crate::regions::laid_over(settings, pairs);
                &theirs
            }
            None => &*settings,
        };
        let temperature = set
            .integer("support_interface_nozzle_temperature")?
            .unwrap_or(0);
        let held = set.flag("enable_support")? == Some(true)
            || set.integer("enforce_support_layers")?.unwrap_or(0) > 0
            || set.integer("raft_layers")?.unwrap_or(0) > 0;
        if temperature > 0 && held {
            let filament = set.integer("support_interface_filament")?.unwrap_or(0);
            asked.push(Asked {
                object: name.clone(),
                filament: usize::try_from(filament).unwrap_or(0),
                temperature,
                matching: set.flag("support_filament_matching")? == Some(true),
            });
        }
    }
    let count = crate::regions::filaments_in(settings);
    let mut taken: BTreeMap<usize, i64> = BTreeMap::new();
    let mut notes: Vec<String> = Vec::new();
    for Asked {
        object,
        filament,
        temperature,
        matching,
    } in asked
    {
        let why = if filament == 0 || filament > count {
            "no filament of its own is set for the support interface".to_owned()
        } else if matching {
            "support_filament_matching picks the filament of the support interface".to_owned()
        } else if model.contains(&filament) {
            format!(
                "filament {} also prints part of a model, so it keeps its own temperatures",
                names.of(filament)
            )
        } else if *taken.entry(filament).or_insert(temperature) != temperature {
            format!(
                "another object already sets another for filament {}",
                names.of(filament)
            )
        } else {
            continue;
        };
        let note = format!(
            "the support interface temperature {temperature} of \"{object}\" is not used: {why}"
        );
        if !notes.contains(&note) {
            notes.push(note);
        }
    }
    let mut own = BTreeMap::new();
    let mut warnings = Vec::new();
    for (filament, temperature) in &taken {
        let bound = |key: &str| -> Result<i64, ConfigError> {
            let all = settings.texts(key).unwrap_or_default();
            Ok((all.get(filament - 1).or(all.first()))
                .and_then(|value| value.trim().parse::<i64>().ok())
                .unwrap_or(0))
        };
        let (low, high) = (
            bound("nozzle_temperature_range_low")?,
            bound("nozzle_temperature_range_high")?,
        );
        if low > 0 && high >= low && !(low..=high).contains(temperature) {
            warnings.push(Warning::InterfaceTemperature {
                temperature: *temperature,
                filament: names.of(*filament),
                low,
                high,
            });
        }
        for key in ["nozzle_temperature", "nozzle_temperature_initial_layer"] {
            let Some(mut all) = settings.texts(key).map(<[String]>::to_vec) else {
                continue;
            };
            let Some(first) = all.first().cloned() else {
                continue;
            };
            own.entry(key.to_owned()).or_insert_with(|| all.join(","));
            // One value is every filament's until one has another.
            all.resize(all.len().max(*filament), first);
            all[filament - 1] = temperature.to_string();
            settings.insert(key, Value::Many(all));
        }
    }
    keep_first_layers(settings, &mut own);
    Ok(Applied {
        own,
        filaments: taken.into_keys().collect(),
        notes,
        warnings,
    })
}

/// A filament whose "Other layers" temperature is 0 keeps the first
/// layer's: written as it is, the 0 would turn its heater off (GCode.cpp
/// `other_layers_nozzle_temperature`, `WipeTower::set_extruder`,
/// PreCoolingInjector.cpp `make_plan`). Put in here once, for the tower, the
/// tool changes, the waiting nozzles and every custom G-code alike; the
/// file's settings still say 0. Where the first layer has 0 too it stays
/// (a printer without a heater).
fn keep_first_layers(settings: &mut Settings, own: &mut BTreeMap<String, String>) {
    const KEY: &str = "nozzle_temperature";
    let (Some(other), Some(first)) = (
        settings.texts(KEY),
        settings.texts("nozzle_temperature_initial_layer"),
    ) else {
        return;
    };
    let kept: Vec<String> = (other.iter().enumerate())
        .map(|(filament, value)| match value.trim().parse::<i64>() {
            Ok(0) => (first.get(filament).or(first.first()))
                .unwrap_or(value)
                .clone(),
            _ => value.clone(),
        })
        .collect();
    if kept != other {
        let joined = other.join(",");
        own.entry(KEY.to_owned()).or_insert(joined);
        settings.insert(KEY, Value::Many(kept));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plate(more: &str) -> Settings {
        Settings::from_json(&format!(
            r#"{{"filament_diameter": ["1.75", "1.75", "1.75"], "enable_support": "1",
                "nozzle_temperature": ["220", "230", "240"],
                "nozzle_temperature_initial_layer": "225",
                "nozzle_temperature_range_low": ["190", "220", "230"],
                "nozzle_temperature_range_high": ["240", "260", "270"],
                "support_interface_nozzle_temperature": "245"{more}}}"#
        ))
        .unwrap()
    }

    fn cube() -> Vec<(String, Option<&'static crate::OwnObject>)> {
        vec![("cube".to_owned(), None)]
    }

    #[test]
    fn what_only_supports_print_gets_the_temperature_on_every_layer() {
        let mut settings = plate(r#", "support_interface_filament": "2""#);
        let Applied { own, notes, .. } = apply(
            &mut settings,
            &cube(),
            &BTreeSet::from([1]),
            Names::default(),
        )
        .unwrap();
        assert!(notes.is_empty(), "{notes:?}");
        assert_eq!(
            settings.texts("nozzle_temperature").unwrap(),
            ["220", "245", "240"]
        );
        // The one value for all is still the others'.
        assert_eq!(
            settings.texts("nozzle_temperature_initial_layer").unwrap(),
            ["225", "245"]
        );
        // The file goes on naming the filaments' own.
        assert_eq!(own["nozzle_temperature"], "220,230,240");
        assert_eq!(own["nozzle_temperature_initial_layer"], "225");
    }

    #[test]
    fn a_temperature_that_cannot_be_used_is_said() {
        let said = |more: &str, model: &[usize]| {
            let mut settings = plate(more);
            let model = model.iter().copied().collect();
            let Applied { own, notes, .. } =
                apply(&mut settings, &cube(), &model, Names::default()).unwrap();
            (own.is_empty(), notes)
        };
        let (kept, notes) = said("", &[1]);
        assert!(kept && notes[0].contains("no filament of its own"));
        let matched = r#", "support_interface_filament": "2", "support_filament_matching": "1""#;
        let (kept, notes) = said(matched, &[1]);
        assert!(kept && notes[0].contains("support_filament_matching"));
        let (kept, notes) = said(r#", "support_interface_filament": "2""#, &[1, 2]);
        assert!(kept && notes[0].contains("prints part of a model"));
        // Used, though it is not recommended.
        let mut settings = plate(r#", "support_interface_filament": "1""#);
        let model = BTreeSet::from([2]);
        let done = apply(&mut settings, &cube(), &model, Names::default()).unwrap();
        assert!(!done.own.is_empty() && done.notes.is_empty());
        let warned: Vec<String> = done.warnings.iter().map(ToString::to_string).collect();
        assert_eq!(
            warned,
            [
                "The support interface temperature 245°C is outside the recommended range of filament 1: 190-240°C."
            ]
        );
        // A filament on another tool is called by its own number.
        let mut settings = plate(r#", "support_interface_filament": "2""#);
        let model = BTreeSet::from([1, 2]);
        let names = Names::new(Some(&[0, 2, 1]));
        let Applied { notes, .. } = apply(&mut settings, &cube(), &model, names).unwrap();
        assert!(notes[0].contains("filament 3 also prints"), "{notes:?}");
        // Nothing to hold up, nothing to say.
        let off = r#", "support_interface_filament": "2", "enable_support": "0""#;
        assert_eq!(said(off, &[1]), (true, Vec::new()));
    }

    #[test]
    fn the_first_objects_temperature_is_the_filaments() {
        let object = |at: usize, temperature: &str| crate::OwnObject {
            object: at,
            name: format!("cube {at}"),
            filament: None,
            settings: vec![(
                "support_interface_nozzle_temperature".to_owned(),
                temperature.to_owned(),
            )],
            volumes: Vec::new(),
            ranges: Vec::new(),
            support_paint: Vec::new(),
            support_paint_cut: Vec::new(),
            support_marks: Vec::new(),
            layer_height_profile: None,
            solid: edge_mesh::Mesh::default(),
        };
        let both = [object(0, "240"), object(1, "250")];
        let objects: Vec<_> = (both.iter())
            .map(|own| (own.name.clone(), Some(own)))
            .collect();
        let mut settings = plate(r#", "support_interface_filament": "2""#);
        let Applied { notes, .. } = apply(
            &mut settings,
            &objects,
            &BTreeSet::from([1]),
            Names::default(),
        )
        .unwrap();
        assert_eq!(settings.texts("nozzle_temperature").unwrap()[1], "240");
        assert!(notes.len() == 1 && notes[0].contains("250 of \"cube 1\""));
    }

    /// Filament 2's other layers at 0 keep its first layer's temperature,
    /// and the file's settings still say 0; 0 on both stays 0.
    #[test]
    fn a_later_layers_temperature_of_0_keeps_the_first_layers() {
        let mut settings = Settings::from_json(
            r#"{"nozzle_temperature": ["220", "0", "0"],
                "nozzle_temperature_initial_layer": ["225", "250", "0"]}"#,
        )
        .unwrap();
        let none = BTreeSet::new();
        let own = apply(&mut settings, &[], &none, Names::default())
            .unwrap()
            .own;
        assert_eq!(
            settings.texts("nozzle_temperature").unwrap(),
            ["220", "250", "0"]
        );
        assert_eq!(own["nozzle_temperature"], "220,0,0");
        assert_eq!(own.len(), 1);
    }
}
