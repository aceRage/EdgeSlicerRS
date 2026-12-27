//! One process with values for each nozzle, and back to one set of them:
//! "Edit nozzles separately" and "Link nozzles" (NozzleProcess.cpp
//! `split_process_per_nozzle`, `link_process_nozzles`). The settings are the
//! per-nozzle ones, speeds, accelerations and jerk
//! (`edge_config::variants::PER_NOZZLE_PROCESS_KEYS`); which value a
//! filament reads is `edge_config::variants::process_entry`.

use edge_config::{Settings, Value, variants};

use crate::nozzle_process::{Layout, fill_mode, flow_mode};

/// Whether each nozzle has its own places in the process and the slicer
/// reads them (`process_nozzles_split`).
pub fn nozzles_split(process: &Settings) -> bool {
    process.flag("process_extruder_values").ok().flatten() == Some(true)
}

/// Whether the process has values for each nozzle size, which cannot be
/// told apart by nozzle as well (Tab.cpp `on_apply_nozzle_to_all`).
pub fn split_by_size(process: &Settings) -> bool {
    variants::place_sizes(process).is_some()
}

/// The process with a place for each of `extruders` nozzles, every one
/// starting from what it prints with now. None where it is so already, has
/// values for each nozzle size, or there are fewer than two nozzles.
pub fn split_nozzles(process: &Settings, extruders: usize) -> Option<Settings> {
    if extruders < 2 || nozzles_split(process) || split_by_size(process) {
        return None;
    }
    let layout = Layout::with_flows(process);
    let fits = layout.extruder_count() == extruders;
    let (ids, names) = if fits {
        (layout.ids.clone(), layout.variants.clone())
    } else {
        layout.for_each_extruder(extruders)
    };
    let mut split = process.clone();
    for key in variants::PER_NOZZLE_PROCESS_KEYS {
        // A setting the preset does not name gets its places too, or there
        // would be nowhere to set it for one nozzle.
        let values = (process.texts(key))
            .or_else(|| edge_config::reference_defaults().texts(key))
            .unwrap_or_default();
        if values.is_empty() {
            continue;
        }
        let in_place = fits && values.len() == ids.len();
        let places = (ids.iter().zip(&names).enumerate())
            .map(|(place, (id, name))| {
                // The first nozzle keeps its places; the others start from
                // the column they are printed with so far.
                let from = if in_place && (*id == 1 || flow_mode(name).is_none()) {
                    place
                } else {
                    layout.column(values.len(), fill_mode(name))
                };
                values[from].clone()
            })
            .collect();
        split.insert(key, Value::Many(places));
    }
    if !fits {
        let ids = ids.iter().map(usize::to_string).collect();
        split.insert("print_extruder_id", Value::Many(ids));
        split.insert("print_extruder_variant", Value::Many(names));
        let any = Value::Many(vec!["0".to_owned()]);
        split.insert("print_extruder_nozzle_diameter", any);
    }
    split.insert("process_extruder_values", Value::One("1".to_owned()));
    Some(split)
}

/// The process with every nozzle on the first one's values, read as one set
/// again. None where it is so already.
pub fn link_nozzles(process: &Settings) -> Option<Settings> {
    if !nozzles_split(process) {
        return None;
    }
    let layout = Layout::with_flows(process);
    let mut linked = process.clone();
    for key in variants::PER_NOZZLE_PROCESS_KEYS {
        let Some(values) = process.texts(key) else {
            continue;
        };
        if layout.extruder_count() == 0 || values.len() != layout.ids.len() {
            continue;
        }
        let places = (layout.variants.iter().enumerate())
            .map(|(place, name)| match flow_mode(name) {
                Some(mode) => values[layout.index(values.len(), 0, mode)].clone(),
                None => values[place].clone(),
            })
            .collect();
        linked.insert(key, Value::Many(places));
    }
    linked.insert("process_extruder_values", Value::One("0".to_owned()));
    Some(linked)
}

/// Whether some nozzle has another value than the first, of the flows both
/// have (PrintConfig.cpp `process_extruder_slots_differ`): what "Link
/// nozzles" asks about.
pub fn nozzles_differ(process: &Settings) -> bool {
    crate::nozzle_process::slots_differ(process)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn many(items: &[&str]) -> Value {
        Value::Many(items.iter().map(|item| (*item).to_owned()).collect())
    }

    /// The U1's: a value for each flow, no places by nozzle.
    fn u1() -> Settings {
        let mut process = Settings::default();
        process.insert("process_flow_support", many(&["standard", "high_flow"]));
        process.insert("outer_wall_speed", many(&["200", "300"]));
        process.insert("inner_wall_speed", many(&["250"]));
        process.insert("wall_loops", Value::One("2".into()));
        process
    }

    #[test]
    fn a_u1_process_gets_two_places_for_each_toolhead() {
        let split = split_nozzles(&u1(), 4).unwrap();
        assert!(nozzles_split(&split));
        assert_eq!(
            split.get("outer_wall_speed"),
            Some(&many(&[
                "200", "300", "200", "300", "200", "300", "200", "300"
            ]))
        );
        assert_eq!(split.get("inner_wall_speed"), Some(&many(&["250"; 8])));
        assert_eq!(
            split.get("print_extruder_id"),
            Some(&many(&["1", "1", "2", "2", "3", "3", "4", "4"]))
        );
        assert_eq!(
            split.texts("print_extruder_variant").unwrap()[..2],
            ["Direct Drive Standard", "Direct Drive High Flow"]
        );
        // One the preset leaves at the default as well.
        assert_eq!(split.texts("ironing_speed").map(<[String]>::len), Some(8));
        // Not one read once for the print, nor any other.
        assert_eq!(split.get("wall_loops"), u1().get("wall_loops"));
        assert!(split.get("slow_down_layers").is_none());
        assert!(!nozzles_differ(&split));
        // Only once, and never for one nozzle.
        assert!(split_nozzles(&split, 4).is_none());
        assert!(split_nozzles(&u1(), 1).is_none());
    }

    #[test]
    fn an_h2d_process_keeps_its_places() {
        let mut process = Settings::default();
        process.insert("print_extruder_id", many(&["1", "1", "1", "2", "2", "2"]));
        let own = [
            "Direct Drive Standard",
            "Direct Drive High Flow",
            "Direct Drive E3D High Flow",
        ];
        process.insert("print_extruder_variant", many(&[own, own].concat()));
        process.insert("outer_wall_speed", many(&["1", "2", "3", "4", "5", "6"]));
        let split = split_nozzles(&process, 2).unwrap();
        // The second starts from what it prints with, the first two; a
        // kind that is neither flow keeps its own.
        assert_eq!(
            split.get("outer_wall_speed"),
            Some(&many(&["1", "2", "3", "1", "2", "6"]))
        );
        assert_eq!(
            split.get("print_extruder_id"),
            process.get("print_extruder_id")
        );
    }

    #[test]
    fn linked_every_nozzle_has_the_firsts_values() {
        assert!(link_nozzles(&u1()).is_none());
        let mut split = split_nozzles(&u1(), 4).unwrap();
        split.insert(
            "outer_wall_speed",
            many(&["200", "300", "50", "60", "200", "300", "200", "300"]),
        );
        assert!(nozzles_differ(&split));
        let linked = link_nozzles(&split).unwrap();
        assert!(!nozzles_split(&linked));
        assert_eq!(
            linked.get("outer_wall_speed"),
            Some(&many(&[
                "200", "300", "200", "300", "200", "300", "200", "300"
            ]))
        );
    }

    #[test]
    fn a_process_by_nozzle_size_is_not_split_by_nozzle() {
        let mut process = split_nozzles(&u1(), 2).unwrap();
        process.insert("process_extruder_values", Value::One("0".into()));
        process.insert(
            "print_extruder_nozzle_diameter",
            many(&["0.4", "0.4", "0.6", "0.6"]),
        );
        assert!(split_by_size(&process));
        assert!(split_nozzles(&process, 2).is_none());
    }
}
