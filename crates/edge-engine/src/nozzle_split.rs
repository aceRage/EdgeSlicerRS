//! One process with values for each nozzle, and back to one set of them:
//! "Edit nozzles separately" and "Link nozzles" (NozzleProcess.cpp
//! `split_process_per_nozzle`, `link_process_nozzles`). The settings are the
//! per-nozzle ones, speeds, accelerations and jerk
//! (`edge_config::variants::PER_NOZZLE_PROCESS_KEYS`); which value a
//! filament reads is `edge_config::variants::process_entry`.
//!
//! And with values for each nozzle size instead: "Edit by nozzle size" and
//! "Link nozzle sizes" (`split_process_per_diameter`,
//! `link_process_diameters`). One process has one or the other.

use edge_config::{Settings, Value, variants};

use crate::nozzle_process::{Layout, fill_mode, flow_mode, same_text, size_text};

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

/// The sizes of a printer's nozzles, each once, the smallest first: those of
/// its heads as the project has them and those in its racks
/// (`printer_nozzle_sizes`).
pub fn nozzle_sizes(settings: &Settings) -> Vec<f64> {
    let own = |key: &str| -> Vec<f64> {
        (settings.texts(key).unwrap_or_default().iter())
            .map(|size| size.trim().parse().unwrap_or(0.0))
            .collect()
    };
    let set = own("nozzle_diameter_override");
    let heads = (own("nozzle_diameter").into_iter().enumerate()).map(|(head, size)| {
        set.get(head)
            .copied()
            .filter(|set| *set > 0.0)
            .unwrap_or(size)
    });
    let racks = crate::rack::racks(settings);
    sorted(heads.chain(racks.iter().flatten().map(|nozzle| nozzle.diameter)))
}

fn sorted(sizes: impl Iterator<Item = f64>) -> Vec<f64> {
    let mut sizes: Vec<f64> = sizes.filter(|size| *size > 0.0).collect();
    sizes.sort_by(f64::total_cmp);
    sizes.dedup_by(|a, b| crate::rack::same(*a, *b));
    sizes
}

/// The process with a place for each of these nozzle sizes, every one
/// starting from what it prints with now. None where it has them already,
/// has values for each nozzle, or there are fewer than two sizes.
pub fn split_sizes(process: &Settings, sizes: &[f64]) -> Option<Settings> {
    let sizes = sorted(sizes.iter().copied());
    if sizes.len() < 2 || nozzles_split(process) || split_by_size(process) {
        return None;
    }
    let layout = Layout::with_flows(process);
    // The places of one tool, for a tool of any number.
    let (_, names) = layout.for_each_extruder(1);
    let places: Vec<(&f64, &String)> = (sizes.iter())
        .flat_map(|size| names.iter().map(move |name| (size, name)))
        .collect();
    let mut split = process.clone();
    for key in variants::PER_NOZZLE_PROCESS_KEYS {
        let values = (process.texts(key))
            .or_else(|| edge_config::reference_defaults().texts(key))
            .unwrap_or_default();
        if !values.is_empty() {
            let of = |name: &str| values[layout.column(values.len(), fill_mode(name))].clone();
            let laid = places.iter().map(|(_, name)| of(name)).collect();
            split.insert(key, Value::Many(laid));
        }
    }
    lay_out(
        &mut split,
        places.iter().map(|_| "0".to_owned()).collect(),
        places.iter().map(|(_, name)| (*name).clone()).collect(),
        places.iter().map(|(size, _)| size_text(**size)).collect(),
    );
    say_flows(&mut split, &layout);
    Some(split)
}

/// The process with every nozzle size on the smallest one's values, read as
/// one set again: a value for each flow. None where it is so already.
pub fn link_sizes(process: &Settings) -> Option<Settings> {
    let sizes = variants::place_sizes(process)?;
    let smallest = sorted(sizes.iter().copied()).first().copied()?;
    let layout = Layout::with_flows(process);
    let (_, names) = layout.for_each_extruder(1);
    let own = |place: &usize| crate::rack::same(sizes[*place], smallest);
    let from: Vec<usize> = (names.iter())
        .map(|name| {
            let of_flow = |place: &usize| {
                own(place) && flow_mode(&layout.variants[*place]) == flow_mode(name)
            };
            (0..sizes.len().min(layout.variants.len()))
                .find(of_flow)
                .or_else(|| (0..sizes.len()).find(own))
                .unwrap_or(0)
        })
        .collect();
    let mut linked = process.clone();
    for key in variants::PER_NOZZLE_PROCESS_KEYS {
        if let Some(values) = (process.texts(key)).filter(|values| values.len() == sizes.len()) {
            let laid = from.iter().map(|place| values[*place].clone()).collect();
            linked.insert(key, Value::Many(laid));
        }
    }
    let ids = names.iter().map(|_| "1".to_owned()).collect();
    say_flows(&mut linked, &layout);
    lay_out(&mut linked, ids, names, vec!["0".to_owned()]);
    Some(linked)
}

fn lay_out(process: &mut Settings, ids: Vec<String>, names: Vec<String>, sizes: Vec<String>) {
    process.insert("print_extruder_id", Value::Many(ids));
    process.insert("print_extruder_variant", Value::Many(names));
    process.insert("print_extruder_nozzle_diameter", Value::Many(sizes));
}

/// The flows of a process that says them by the names of its places alone,
/// which are others now.
fn say_flows(process: &mut Settings, layout: &Layout) {
    if layout.flow_support.len() > 1 {
        let flows = layout.flow_support.clone();
        process.insert("process_flow_support", Value::Many(flows));
    }
}

/// Whether some nozzle size has another value than the first, of the flows
/// both have: what "Link nozzle sizes" asks about.
pub fn sizes_differ(process: &Settings) -> bool {
    let Some(sizes) = variants::place_sizes(process) else {
        return false;
    };
    let names = process.texts("print_extruder_variant").unwrap_or_default();
    let first = |place: usize| (0..place).find(|own| names.get(*own) == names.get(place));
    variants::PER_NOZZLE_PROCESS_KEYS.iter().any(|key| {
        let values = process.texts(key).unwrap_or_default();
        values.len() == sizes.len()
            && (1..values.len()).any(|place| {
                first(place).is_some_and(|own| !same_text(&values[own], &values[place]))
            })
    })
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

    #[test]
    fn a_process_gets_a_place_for_each_size_and_flow() {
        let split = split_sizes(&u1(), &[0.6, 0.4, 0.4]).unwrap();
        assert!(split_by_size(&split) && !nozzles_split(&split));
        assert_eq!(
            split.get("print_extruder_nozzle_diameter"),
            Some(&many(&["0.4", "0.4", "0.6", "0.6"]))
        );
        assert_eq!(split.get("print_extruder_id"), Some(&many(&["0"; 4])));
        assert_eq!(
            split.get("outer_wall_speed"),
            Some(&many(&["200", "300", "200", "300"]))
        );
        assert_eq!(split.get("inner_wall_speed"), Some(&many(&["250"; 4])));
        assert_eq!(split.texts("ironing_speed").map(<[String]>::len), Some(4));
        assert!(!sizes_differ(&split));
        // One or the other, once, and for two sizes.
        assert!(split_sizes(&split, &[0.4, 0.8]).is_none());
        assert!(split_nozzles(&split, 4).is_none());
        assert!(split_sizes(&split_nozzles(&u1(), 4).unwrap(), &[0.4, 0.6]).is_none());
        assert!(split_sizes(&u1(), &[0.4, 0.4]).is_none());
    }

    #[test]
    fn linked_every_size_has_the_smallests_values() {
        assert!(link_sizes(&u1()).is_none());
        let mut split = split_sizes(&u1(), &[0.4, 0.6]).unwrap();
        split.insert("outer_wall_speed", many(&["1", "2", "3", "4"]));
        assert!(sizes_differ(&split));
        let linked = link_sizes(&split).unwrap();
        assert!(!split_by_size(&linked));
        assert_eq!(linked.get("outer_wall_speed"), Some(&many(&["1", "2"])));
        assert_eq!(linked.get("inner_wall_speed"), Some(&many(&["250", "250"])));
        assert_eq!(linked.get("print_extruder_id"), Some(&many(&["1", "1"])));
    }

    /// Bambu's say their flows by the names of their places alone, which a
    /// process by size has others of.
    #[test]
    fn a_bambu_process_keeps_its_two_flows() {
        let mut process = Settings::default();
        process.insert("print_extruder_id", many(&["1", "1", "2", "2"]));
        let own = ["Direct Drive Standard", "Direct Drive High Flow"];
        process.insert("print_extruder_variant", many(&[own, own].concat()));
        process.insert("outer_wall_speed", many(&["1", "2", "3", "4"]));
        let split = split_sizes(&process, &[0.4, 0.6]).unwrap();
        assert_eq!(
            split.get("outer_wall_speed"),
            Some(&many(&["1", "2", "1", "2"]))
        );
        let linked = link_sizes(&split).unwrap();
        assert_eq!(linked.get("outer_wall_speed"), Some(&many(&["1", "2"])));
        assert_eq!(
            linked.get("process_flow_support"),
            Some(&many(&["standard", "high_flow"]))
        );
    }

    #[test]
    fn the_sizes_are_those_of_the_heads_and_the_racks() {
        let mut printer = Settings::default();
        printer.insert("nozzle_diameter", many(&["0.4"; 4]));
        assert_eq!(nozzle_sizes(&printer), [0.4]);
        printer.insert("nozzle_diameter_override", many(&["0", "0.6", "0", "0.2"]));
        assert_eq!(nozzle_sizes(&printer), [0.2, 0.4, 0.6]);
        let mut rack = Settings::default();
        rack.insert("nozzle_diameter", many(&["0.4", "0.4"]));
        rack.insert("extruder_max_nozzle_count", many(&["1", "6"]));
        rack.insert("extruder_rack_nozzle_diameter", many(&["", "0.4,0.8"]));
        assert_eq!(nozzle_sizes(&rack), [0.4, 0.8]);
    }
}
