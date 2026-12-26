//! The settings panel's check ([`edge_engine::followed`]) over every
//! printer the profiles bring.

use std::{collections::HashSet, path::Path, sync::Mutex};

use edge_config::{Kind, Vendor};
use edge_engine::{Chosen, Overrides};
use rayon::prelude::*;

/// A slice tells the printer's own G-code of the file, its objects and the
/// time; the check tells it as much, so that none is refused for a variable
/// a slice does set (FLSun's "input_filename_base" was).
#[test]
fn no_shipped_printer_is_refused_for_a_variable_a_slice_sets() {
    let profiles =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../reference/EdgeSlicer/resources/profiles");
    let printers: Vec<(String, String)> = Vendor::list(&profiles)
        .unwrap()
        .into_iter()
        .filter_map(|name| Vendor::open(&profiles, &name).ok())
        .flat_map(|vendor| {
            (vendor.names(Kind::Machine))
                .map(|name| (vendor.name().to_owned(), name.to_owned()))
                .collect::<Vec<_>>()
        })
        .collect();
    // Many a printer has another's G-code to the letter: once is enough.
    let seen: Mutex<HashSet<Vec<String>>> = Mutex::default();
    let checked: Vec<Option<String>> = (printers.par_chunks(16))
        .flat_map_iter(|some| {
            let mut open: Option<Vendor> = None;
            let mut said = Vec::new();
            for (of, name) in some {
                if open.as_ref().is_none_or(|vendor| vendor.name() != of) {
                    open = Some(Vendor::open(&profiles, of).unwrap());
                }
                let vendor = open.as_ref().unwrap();
                let Ok(machine) = vendor.resolve(Kind::Machine, name) else {
                    continue;
                };
                if machine.text("instantiation") != Some("true") {
                    continue;
                }
                let codes = (machine.iter())
                    .filter(|(key, _)| key.ends_with("gcode"))
                    .map(|(key, value)| format!("{key} {value:?}"))
                    .collect();
                if !seen.lock().unwrap().insert(codes) {
                    continue;
                }
                let preset = |kind, name: Option<&str>| {
                    let name = name?;
                    Some((name.to_owned(), vendor.resolve(kind, name).ok()?))
                };
                let process = preset(Kind::Process, machine.text("default_print_profile"));
                let filament = (machine.texts("default_filament_profile"))
                    .and_then(|names| preset(Kind::Filament, names.first().map(String::as_str)));
                let chosen = Chosen {
                    machine: Some((name.clone(), machine)),
                    process,
                    filaments: filament.into_iter().collect(),
                };
                let overrides = Overrides {
                    profiles: Some(profiles.clone()),
                    ..Overrides::default()
                };
                let refused = edge_engine::followed(&chosen, &overrides, None).refused;
                said.push(refused.map(|why| format!("{name}: {why}")));
            }
            said
        })
        .collect();
    assert!(checked.len() > 200, "{} printers", checked.len());
    let refused: Vec<&String> = checked.iter().flatten().collect();
    assert!(
        refused.is_empty(),
        "{} of {}: {refused:#?}",
        refused.len(),
        checked.len()
    );
}
