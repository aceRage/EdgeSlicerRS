//! Filaments put on other tools of a toolchanger than their own
//! (`filament_nozzle_assignment`, "Print on nozzle"): the G-code names
//! those tools (the reference's ToolSlots.cpp `filament_output_tools`,
//! `filament_values_to_tool_space`).
//!
//! The reference slices with the filaments' numbers and gives the tools'
//! as it writes. Here the whole job is renumbered before it is sliced:
//! filament n + 1 is then what tool n holds, in the settings, the model,
//! its paint and the changes at its layers, and nothing after it can take
//! one number for the other. [`crate::Job::tools`] says which was which.

use std::collections::BTreeSet;

use edge_config::{Settings, Value};

use crate::features::{KEYS, number};
use crate::{Failure, Loaded};

/// The features' filaments that are filament 1 where nothing names one.
const FIRST: [&str; 3] = [
    "wall_filament",
    "sparse_infill_filament",
    "solid_infill_filament",
];

/// The filament the prime tower's wall and fill are laid in, 0 for none.
const TOWER: &str = "wipe_tower_filament";

/// Settings beside the features' that name one filament, 0 for none.
const OTHERS: [&str; 4] = [
    "support_filament",
    "support_interface_filament",
    "brim_filament_id",
    edge_config::object_own::FILAMENT,
];

/// Renumbers the job where a filament on the plate prints from another
/// tool than its own: the tool of each filament, both from 0; none where
/// every one is on its own.
pub(crate) fn place(
    loaded: &mut Loaded,
    settings: &mut Settings,
    remarks: &mut Vec<String>,
) -> Result<Option<Vec<usize>>, Failure> {
    let assigned = settings
        .texts("filament_nozzle_assignment")
        .unwrap_or_default();
    if assigned.iter().all(|tool| number(tool) == 0) {
        return Ok(None);
    }
    let used = used(loaded, settings)?;
    let Some(tools) = output_tools(settings, &used, remarks)? else {
        return Ok(None);
    };
    let numbers = with_mixed(settings, &tools);
    renumber(settings, &tools);
    renumber_loaded(loaded, &numbers);
    Ok(Some(tools))
}

/// The filaments the plate prints in, from 1: those of its parts and their
/// features, painted on them, of supports, rafts and brims, changed to at a
/// layer, and the prime tower's. One set for what the plate has not is not
/// among them: it must not take a tool from one that prints.
fn used(loaded: &Loaded, settings: &Settings) -> Result<Vec<usize>, Failure> {
    let count = crate::regions::filaments_in(settings);
    let own = loaded.own.as_slice();
    let object_at = |place: Option<usize>| own.iter().find(|own| Some(own.object) == place);
    let find = |pairs: &[(String, String)], key: &str| -> Option<String> {
        (pairs.iter().find(|(name, _)| name == key)).map(|(_, value)| value.clone())
    };
    // Whether anything of an object is filled: itself, a part or modifier
    // of it, or a range of its layers.
    let filled = |object: Option<&crate::OwnObject>| {
        const KEY: &str = "sparse_infill_density";
        let some = |text: String| text.trim().trim_end_matches('%').parse::<f64>() != Ok(0.0);
        let whole = object
            .and_then(|own| find(&own.settings, KEY))
            .or_else(|| settings.text(KEY).map(str::to_owned));
        let within = object.into_iter().flat_map(|own| {
            let parts = own.volumes.iter().map(|part| &part.settings);
            parts.chain(own.ranges.iter().map(|range| &range.settings))
        });
        whole.is_none_or(some) || within.filter_map(|pairs| find(pairs, KEY)).any(some)
    };
    let mut used = BTreeSet::new();
    // As the slice counts them for the filament changes at its layers
    // (`crate::layer_codes::switches`), which goes by what is set.
    let mut named = BTreeSet::new();
    let mut objects = BTreeSet::new();
    for body in &loaded.bodies {
        let features = crate::pipeline::body_features(settings, own, body);
        used.extend(features.printed(filled(object_at(body.object))));
        let own = crate::mixed::used_in(settings, &features);
        // What a picture leaves bare is in the part's own filament.
        if own.len() > features.used().len() {
            used.insert(features.given());
        }
        named.extend(own);
        objects.insert(body.object);
    }
    for object in own {
        let filled = filled(Some(object));
        let mut add = |filament: Option<usize>, pairs: &[(String, String)]| {
            let theirs = (pairs.iter())
                .filter(|(key, _)| key == "extruder" || KEYS.contains(&key.as_str()))
                .map(|(key, value)| (filled || key != "sparse_infill_filament", number(value)));
            for (prints, filament) in filament.map(|own| (true, own)).into_iter().chain(theirs) {
                used.extend(prints.then_some(filament));
                named.insert(filament);
            }
        };
        for volume in &object.volumes {
            if volume.kind == edge_3mf::PartKind::Modifier {
                add(volume.filament, &volume.settings);
            }
        }
        for range in &object.ranges {
            add(None, &range.settings);
        }
    }
    let painted = (loaded.painted.iter())
        .flat_map(|painted| &painted.facets)
        .map(|facet| usize::from(facet.filament));
    for filament in painted {
        used.insert(filament);
        named.insert(filament);
    }
    let by_object = settings.text("print_sequence") == Some("by object");
    let raft = |object: Option<&crate::OwnObject>| {
        (object.and_then(|own| find(&own.settings, "raft_layers")))
            .or_else(|| settings.text("raft_layers").map(str::to_owned))
            .is_some_and(|layers| number(&layers) > 0)
    };
    let several = objects.len() > 1;
    for place in objects {
        let object = object_at(place);
        used.extend(crate::pipeline::support_filaments(settings, object));
        // No brim round a raft, and printed object by object it is laid in
        // the filament an object starts with.
        if by_object || raft(object) {
            continue;
        }
        let theirs = object.and_then(|object| crate::regions::object_brim(settings, object));
        let brim =
            edge_adhesion::AdhesionSettings::from_settings(theirs.as_ref().unwrap_or(settings))?;
        used.extend(crate::features::brim_filament(settings, object, &brim));
    }
    let real = |filament: &usize| (1..=count).contains(filament);
    // A mixed filament prints in those it is made of.
    let mut used: BTreeSet<usize> = crate::mixed::loaded_of(settings, used)
        .into_iter()
        .collect();
    let mut named: BTreeSet<usize> = crate::mixed::loaded_of(settings, named)
        .into_iter()
        .collect();
    named.retain(real);
    let named: Vec<usize> = named.into_iter().collect();
    let changes = crate::layer_codes::switches(
        loaded.custom_gcode.as_ref(),
        settings,
        &named,
        several && by_object,
        crate::Names::default(),
    )
    .0;
    used.extend(changes.into_iter().map(|(_, filament)| filament));
    used.retain(real);
    // Its wall and fill, on the layers that change to it.
    if used.len() > 1 && settings.flag("enable_prime_tower")? == Some(true) {
        used.extend(settings.text(TOWER).map(number).filter(real));
    }
    Ok(used.into_iter().collect())
}

/// The tool, from 0, each filament's G-code names where one of `used`
/// (from 1, in order) prints from another tool than its own; none where
/// every one is on its own. The filaments nothing prints in are spread
/// over the tools left free, so no two share one.
///
/// Where two print from one tool the reference warns and names each
/// filament's own tool. So it is here while those have the same nozzle;
/// where they have not, in size or in flow, the file would print a filament
/// from a nozzle it was not sliced for, and is refused; so is one that has
/// no tool of its own.
fn output_tools(
    settings: &Settings,
    used: &[usize],
    remarks: &mut Vec<String>,
) -> Result<Option<Vec<usize>>, Failure> {
    let sizes = settings.texts("nozzle_diameter").unwrap_or_default();
    let tools = sizes.len();
    if tools < 2
        || settings.flag("single_extruder_multi_material")? == Some(true)
        || crate::pipeline::groups_onto_nozzles(settings)
    {
        return Ok(None);
    }
    let tool_of = |filament: usize| {
        edge_config::variants::process_extruder(settings, tools, filament - 1).min(tools - 1)
    };
    let filaments = edge_config::filaments::count(settings).max(used.last().copied().unwrap_or(0));
    let mut out: Vec<Option<usize>> = vec![None; filaments];
    let mut taken = vec![None; tools];
    for &filament in used {
        let tool = tool_of(filament);
        if let Some(other) = taken[tool] {
            let flows = settings.texts("nozzle_volume_type").unwrap_or_default();
            let flow = |tool: usize| flows.get(tool).map_or("Standard", |flow| flow.trim());
            let size = |tool: usize| sizes[tool].trim().parse::<f64>().ok();
            let same = |filament: usize| {
                let (own, tool) = (filament - 1, tool_of(filament));
                own < tools && size(own) == size(tool) && flow(own) == flow(tool)
            };
            if used.iter().all(|filament| same(*filament)) {
                remarks.push(
                    "Two filaments are set to print on the same nozzle. The G-code names each \
                     filament's own tool, so map the filaments to that nozzle when you send the \
                     print."
                        .to_owned(),
                );
                return Ok(None);
            }
            let why = match used.iter().find(|filament| **filament > tools) {
                Some(more) => format!("filament {more} has no nozzle of its own"),
                None => "the nozzles are of different sizes or flows".to_owned(),
            };
            return Err(format!(
                "filament_nozzle_assignment: filaments {other} and {filament} are both set to \
                 print on T{}, and {why}; put each on a nozzle of its own",
                tool + 1
            )
            .into());
        }
        taken[tool] = Some(filament);
        out[filament - 1] = Some(tool);
    }
    for (filament, place) in out.iter_mut().enumerate() {
        if place.is_none() {
            let own = (filament < tools && taken[filament].is_none()).then_some(filament);
            *place = own.or_else(|| taken.iter().position(Option::is_none));
            if let Some(tool) = *place {
                taken[tool] = Some(filament + 1);
            }
        }
    }
    // More filaments than tools: those left print nothing, and stand after
    // the tools.
    let mut after = tools..;
    let out: Vec<usize> = (out.into_iter())
        .map(|tool| tool.unwrap_or_else(|| after.next().unwrap_or(tools)))
        .collect();
    let same = (out.iter().enumerate()).all(|(filament, tool)| filament == *tool);
    Ok((!same).then_some(out))
}

/// The number, from 1, of the tool that prints filament `filament`; 0 for
/// 0. One the print has not stays one it has not.
fn number_of(tools: &[usize], filament: usize) -> usize {
    match filament {
        0 => 0,
        _ => (tools.get(filament - 1)).map_or(filament + slots(tools), |tool| tool + 1),
    }
}

/// `tools` with the mixed filaments after them, which stay the last in their
/// order.
fn with_mixed(settings: &Settings, tools: &[usize]) -> Vec<usize> {
    let mixed = crate::mixed::numbers(settings) - crate::regions::filaments_in(settings);
    let slots = slots(tools);
    (tools.iter().copied())
        .chain(slots..slots + mixed)
        .collect()
}

/// How many tools the renumbered lists are for.
fn slots(tools: &[usize]) -> usize {
    tools.iter().max().map_or(0, |most| most + 1)
}

/// A setting that names a filament for a feature, renumbered: one the
/// print has not is as if it were not set ([`Features::within`]), for
/// supports the first ([`crate::support_filaments::Tools`]).
fn renumbered(tools: &[usize], key: &str, value: &str) -> String {
    let filament = number(value);
    let filament = if key != "extruder" && filament > tools.len() {
        usize::from(FIRST.contains(&key) || key.starts_with("support_"))
    } else {
        filament
    };
    number_of(tools, filament).to_string()
}

fn names_filament(key: &str) -> bool {
    key == "extruder" || KEYS.contains(&key) || OTHERS.contains(&key) || key == TOWER
}

/// Gives the filaments' lists an entry for each: a filament past the end of
/// one reads its first ([`edge_gcode::PrintSettings::for_filament`]), which
/// has to go with it to its tool.
fn whole_lists(settings: &mut Settings, filaments: usize) {
    /// How many filaments there are is read from these.
    const COUNTED: [&str; 3] = [
        "filament_settings_id",
        "filament_colour",
        "filament_diameter",
    ];
    let short: Vec<(String, Vec<String>)> = (settings.iter())
        .filter(|(key, _)| edge_config::filaments::is_per_filament(key))
        .filter_map(|(key, value)| {
            let counted = COUNTED.contains(&key);
            let mut items = match value {
                Value::Many(items) => items.clone(),
                Value::One(item) if counted => vec![item.clone()],
                Value::One(_) => return None,
            };
            let first = items.first()?.clone();
            (items.len() < filaments && (counted || items.len() > 1)).then(|| {
                items.resize(filaments, first);
                (key.to_owned(), items)
            })
        })
        .collect();
    for (key, items) in short {
        settings.insert(&key, Value::Many(items));
    }
}

/// The settings as if each filament had been on its own tool from the
/// start.
pub(crate) fn renumber(settings: &mut Settings, tools: &[usize]) {
    let filaments = tools.len();
    let slots = slots(tools);
    let filament_of = |tool: usize| tools.iter().position(|own| *own == tool).unwrap_or(0);
    let sources: Vec<usize> = (0..slots).map(filament_of).collect();
    let numbers = with_mixed(settings, tools);
    whole_lists(settings, filaments);
    let mut out = edge_config::filaments::reslot(settings, &sources, |filament| filament);
    // What the nozzles' processes gave each filament.
    for (key, value) in settings.iter() {
        if let Value::Many(items) = value
            && items.len() == filaments
            && crate::nozzle_process::is_per_filament(key)
        {
            let laid = sources.iter().map(|source| items[*source].clone());
            out.insert(key, Value::Many(laid.collect()));
        }
    }
    // Purged from one filament to another, a block for each extruder, and
    // for each filament loaded and unloaded.
    if let Some(matrix) = settings.texts("flush_volumes_matrix")
        && !matrix.is_empty()
        && matrix.len().is_multiple_of(filaments * filaments)
    {
        let laid = (matrix.chunks(filaments * filaments))
            .flat_map(|block| {
                let sources = &sources;
                sources.iter().flat_map(move |from| {
                    (sources.iter()).map(move |to| block[from * filaments + to].clone())
                })
            })
            .collect();
        out.insert("flush_volumes_matrix", Value::Many(laid));
    }
    if let Some(vector) = settings.texts("flush_volumes_vector")
        && vector.len() == 2 * filaments
    {
        let laid = (sources.iter())
            .flat_map(|source| vector[2 * source..2 * source + 2].to_vec())
            .collect();
        out.insert("flush_volumes_vector", Value::Many(laid));
    }
    for key in KEYS.into_iter().chain(OTHERS).chain([TOWER]) {
        let named = settings.text(key).filter(|value| number(value) > 0);
        if let Some(value) = named.or(FIRST.contains(&key).then_some("1")) {
            out.insert(key, Value::One(renumbered(&numbers, key, value)));
        }
    }
    if let Ok(mixed) = crate::mixed::read(settings)
        && !mixed.rows().is_empty()
    {
        let (mixed, _) = mixed.moved(slots, |filament| Some(number_of(tools, filament)));
        mixed.write(&mut out);
    }
    if let Some(order) = settings.text("toolchange_cyclic_order") {
        let order: Vec<String> = (order.split(','))
            .map(|filament| match number(filament) {
                0 => filament.to_owned(),
                filament => number_of(tools, filament).to_string(),
            })
            .collect();
        out.insert("toolchange_cyclic_order", Value::One(order.join(",")));
    }
    // Each range of layers: its first and last, then the filaments.
    let ranges = settings
        .text("other_layers_print_sequence_nums")
        .map_or(0, number);
    if let Some(order) = settings.texts("other_layers_print_sequence")
        && ranges > 0
        && order.len().is_multiple_of(ranges)
        && order.len() / ranges > 2
    {
        let laid = (order.chunks(order.len() / ranges))
            .flat_map(|range| {
                (range.iter().enumerate()).map(|(at, value)| match at {
                    0 | 1 => value.clone(),
                    _ => number_of(tools, number(value)).to_string(),
                })
            })
            .collect();
        out.insert("other_layers_print_sequence", Value::Many(laid));
    }
    // Each on its own tool now; said where there are more filaments than
    // tools, which else go by the filament map.
    let extruders = settings.texts("nozzle_diameter").map_or(0, <[String]>::len);
    let assigned = if slots > extruders {
        (0..slots)
            .map(|slot| if slot < extruders { slot + 1 } else { 0 }.to_string())
            .collect()
    } else {
        Vec::new()
    };
    out.insert("filament_nozzle_assignment", Value::Many(assigned));
    *settings = out;
}

fn renumber_loaded(loaded: &mut Loaded, tools: &[usize]) {
    let pairs = |pairs: &mut Vec<(String, String)>| {
        for (key, value) in pairs.iter_mut().filter(|(key, _)| names_filament(key)) {
            // 0 is the setting's own "default" and stays.
            if number(value) > 0 {
                *value = renumbered(tools, key, value);
            }
        }
    };
    let filament = |filament: &mut Option<usize>| {
        *filament = filament.map(|filament| number_of(tools, filament));
    };
    for body in &mut loaded.bodies {
        body.filament = number_of(tools, body.filament);
    }
    for facet in loaded.painted.iter_mut().flat_map(|one| &mut one.facets) {
        let tool = number_of(tools, usize::from(facet.filament));
        facet.filament = u8::try_from(tool).unwrap_or(u8::MAX);
    }
    for object in &mut loaded.own {
        filament(&mut object.filament);
        pairs(&mut object.settings);
        for volume in &mut object.volumes {
            filament(&mut volume.filament);
            pairs(&mut volume.settings);
        }
        for range in &mut object.ranges {
            pairs(&mut range.settings);
        }
    }
    for own in &mut loaded.first_layer_sequence {
        *own = u32::try_from(number_of(tools, *own as usize)).unwrap_or(*own);
    }
    for item in loaded
        .custom_gcode
        .iter_mut()
        .flat_map(|one| &mut one.items)
    {
        if let Ok(own) = usize::try_from(item.extruder) {
            // One past the last is the first (`crate::layer_codes::switches`).
            let own = if own > tools.len() { 1 } else { own };
            item.extruder = i32::try_from(number_of(tools, own)).unwrap_or(item.extruder);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::Features;

    fn u1(filaments: usize, assigned: &str) -> Settings {
        let colours = vec![r##""#FFFFFF""##; filaments].join(",");
        Settings::from_json(&format!(
            r#"{{"nozzle_diameter": ["0.4", "0.4", "0.4", "0.4"],
                "filament_colour": [{colours}], "filament_nozzle_assignment": [{assigned}]}}"#
        ))
        .unwrap()
    }

    /// The reference's G-code of the same projects names these tools.
    #[test]
    fn a_filament_takes_the_tool_it_is_put_on() {
        let tools = |filaments, assigned, used: &[usize]| {
            output_tools(&u1(filaments, assigned), used, &mut Vec::new()).unwrap()
        };
        assert_eq!(tools(2, r#""0", "4""#, &[1, 2]), Some(vec![0, 3]));
        // One nothing prints in gives way.
        assert_eq!(tools(3, r#""2", "0", "0""#, &[1, 3]), Some(vec![1, 0, 2]));
        // On its own tool, or not printed in: as it was.
        assert_eq!(tools(2, r#""1", "2""#, &[1, 2]), None);
        assert_eq!(tools(2, r#""0", "4""#, &[1]), None);
        assert_eq!(tools(2, "", &[1, 2]), None);
    }

    /// The reference's words where the nozzles are alike; a file it writes
    /// for unlike ones prints one filament from the other's size.
    #[test]
    fn two_filaments_on_one_tool_are_refused_where_the_nozzles_differ() {
        let mut settings = u1(2, r#""2", "0""#);
        let mut said = Vec::new();
        assert_eq!(output_tools(&settings, &[1, 2], &mut said).unwrap(), None);
        assert!(said[0].starts_with("Two filaments are set to print on the same nozzle."));
        settings.insert(
            "nozzle_diameter",
            Value::Many(["0.4", "0.6", "0.4", "0.4"].map(str::to_owned).to_vec()),
        );
        let refused = output_tools(&settings, &[1, 2], &mut said)
            .unwrap_err()
            .to_string();
        assert!(
            refused.contains("filaments 1 and 2 are both set to print on T2"),
            "{refused}"
        );
    }

    /// Lists as the reference's G-code of such a project has them: a tool
    /// nothing prints from has filament 1's.
    #[test]
    fn the_settings_go_with_the_filaments_to_their_tools() {
        let mut settings = u1(2, r#""3", "1""#);
        let many = |values: &[&str]| Value::Many(values.iter().map(|v| (*v).to_owned()).collect());
        settings.insert("filament_colour", many(&["#111111", "#222222"]));
        settings.insert("flush_volumes_matrix", many(&["0", "12", "21", "0"]));
        settings.insert("flush_volumes_vector", many(&["1", "2", "3", "4"]));
        settings.insert("support_filament", Value::One("2".into()));
        settings.insert("support_interface_filament", Value::One("0".into()));
        settings.insert("toolchange_cyclic_order", Value::One("2,1".into()));
        settings.insert("wipe_tower_filament", Value::One("1".into()));
        renumber(&mut settings, &[2, 0]);
        let texts = |key: &str| settings.texts(key).unwrap().join(",");
        assert_eq!(texts("filament_colour"), "#222222,#111111,#111111");
        assert_eq!(texts("flush_volumes_matrix"), "0,21,21,12,0,0,12,0,0");
        assert_eq!(texts("flush_volumes_vector"), "3,4,1,2,1,2");
        assert_eq!(settings.text("support_filament"), Some("1"));
        assert_eq!(settings.text("support_interface_filament"), Some("0"));
        assert_eq!(settings.text("toolchange_cyclic_order"), Some("1,3"));
        assert_eq!(settings.text("wipe_tower_filament"), Some("3"));
        // What nothing names a filament for prints in filament 1.
        assert_eq!(settings.text("wall_filament"), Some("3"));
        assert_eq!(texts("filament_nozzle_assignment"), "");
    }

    /// What a plate names filaments in: a part's own, one it is given
    /// nothing for, paint, a feature, a change at a layer, and the first
    /// layer's order; and which of them count as printed in.
    #[test]
    fn the_model_goes_with_the_filaments_too() {
        let mesh = || {
            edge_mesh::Mesh::from_triangle_soup(edge_mesh::primitives::cuboid([0.0; 3], [10.0; 3]))
        };
        let mut loaded = crate::load::lone(std::path::Path::new("cube.3mf"), mesh()).unwrap();
        let mut given = loaded.bodies[0].clone();
        (given.filament, given.given) = (2, true);
        loaded.bodies.push(given);
        let facet = |filament| edge_3mf::Facet {
            corners: Default::default(),
            filament,
        };
        loaded.painted.push(edge_3mf::Painted {
            name: String::new(),
            object: None,
            negative: None,
            facets: vec![facet(0), facet(3)],
            parts: Vec::new(),
            painted_parts: Vec::new(),
            part_cuts: Vec::new(),
            negative_cut: None,
        });
        let item = |kind, extruder| edge_3mf::CustomItem {
            print_z: 1.0,
            kind,
            extruder,
            color: String::new(),
            extra: String::new(),
            gcode: String::new(),
        };
        loaded.custom_gcode = Some(edge_3mf::CustomGcode {
            mode: None,
            items: vec![item(edge_3mf::CustomKind::ToolChange, 2)],
        });
        loaded.first_layer_sequence = vec![3, 1, 2];
        let mut settings = u1(4, r#""4", "0", "1", "0""#);
        settings.insert("filament_diameter", Value::Many(vec!["1.75".to_owned(); 4]));
        assert_eq!(used(&loaded, &settings).unwrap(), [1, 2, 3]);
        let tools = place(&mut loaded, &mut settings, &mut Vec::new()).unwrap();
        assert_eq!(tools.unwrap(), [3, 1, 0, 2]);
        let bodies: Vec<usize> = loaded.bodies.iter().map(|body| body.filament).collect();
        assert_eq!(bodies, [4, 2]);
        let facets = &loaded.painted[0].facets;
        assert_eq!((facets[0].filament, facets[1].filament), (0, 1));
        assert_eq!(loaded.custom_gcode.unwrap().items[0].extruder, 2);
        assert_eq!(loaded.first_layer_sequence, [1, 4, 2]);
        // A part without a filament of its own prints in the project's 1.
        assert_eq!(Features::of_plate(&settings).used(), [4]);
    }

    /// A cube in filament 1 of four, with settings of its own.
    fn cube(own: &[(&str, &str)], part: &[(&str, &str)]) -> Loaded {
        let mesh = |side: f32| {
            let soup = edge_mesh::primitives::cuboid([0.0; 3], [side; 3]);
            edge_mesh::Mesh::from_triangle_soup(soup)
        };
        let pairs = |all: &[(&str, &str)]| -> Vec<(String, String)> {
            (all.iter())
                .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
                .collect()
        };
        let mut loaded = crate::load::lone(std::path::Path::new("cube.3mf"), mesh(10.0)).unwrap();
        loaded.bodies[0].object = Some(0);
        loaded.bodies[0].part = Some((0, 0));
        loaded.own.push(crate::OwnObject {
            object: 0,
            name: String::new(),
            filament: Some(1),
            settings: pairs(own),
            volumes: vec![crate::OwnVolume {
                placed: None,
                kind: edge_3mf::PartKind::Normal,
                name: String::new(),
                filament: None,
                settings: pairs(part),
                mesh: edge_mesh::Mesh::default(),
                cut: None,
            }],
            ranges: Vec::new(),
            support_paint: Vec::new(),
            support_paint_cut: Vec::new(),
            support_marks: Vec::new(),
            layer_height_profile: None,
            solid: edge_mesh::Mesh::default(),
        });
        loaded
    }

    fn set(pairs: &[(&str, &str)]) -> Settings {
        let mut settings = u1(4, r#""0", "4", "0", "0""#);
        settings.insert("filament_diameter", Value::Many(vec!["1.75".to_owned(); 4]));
        for (key, value) in pairs {
            settings.insert(*key, Value::One((*value).to_owned()));
        }
        settings
    }

    /// A raft without supports, and the dense layers under one part, print
    /// in the filament chosen for them.
    #[test]
    fn rafts_and_a_parts_interface_print_in_their_filaments() {
        let plain = cube(&[], &[]);
        let printed = |loaded: &Loaded, pairs: &[(&str, &str)]| used(loaded, &set(pairs)).unwrap();
        let raft = [("raft_layers", "3"), ("support_filament", "2")];
        assert_eq!(printed(&plain, &raft), [1, 2]);
        assert_eq!(printed(&cube(&raft, &[]), &[]), [1, 2]);
        let part = cube(&[], &[("support_interface_filament", "2")]);
        assert_eq!(printed(&part, &[("enable_support", "1")]), [1, 2]);
        assert_eq!(printed(&part, &[]), [1]);
        // And so go to its tool.
        let mut settings = set(&raft);
        let tools = place(&mut cube(&[], &[]), &mut settings, &mut Vec::new()).unwrap();
        assert_eq!(tools.unwrap()[1], 3);
        assert_eq!(settings.text("support_filament"), Some("4"));
    }

    /// Filaments set for what the plate has not take no tool.
    #[test]
    fn what_does_not_print_puts_no_filament_on_the_plate() {
        let printed = |own: &[(&str, &str)], pairs: &[(&str, &str)]| {
            used(&cube(own, &[]), &set(pairs)).unwrap()
        };
        let brim = [("brim_filament_id", "2"), ("brim_width", "5")];
        let with = |more: (&'static str, &'static str)| [brim[0], brim[1], more];
        assert_eq!(printed(&[], &with(("brim_type", "no_brim"))), [1]);
        assert_eq!(printed(&[], &with(("brim_type", "outer_only"))), [1, 2]);
        assert_eq!(printed(&[("support_filament", "2")], &[]), [1]);
        // Fill at 0 %, unless something in the object is filled.
        let sparse = ("sparse_infill_filament", "2");
        assert_eq!(
            printed(&[sparse], &[("sparse_infill_density", "15%")]),
            [1, 2]
        );
        assert_eq!(printed(&[sparse], &[("sparse_infill_density", "0%")]), [1]);
        // The tower's, where there is a tower.
        let tower = [("wipe_tower_filament", "2"), ("enable_prime_tower", "1")];
        assert_eq!(printed(&[], &tower), [1]);
        assert_eq!(printed(&[("outer_wall_filament", "3")], &tower), [1, 2, 3]);
        assert_eq!(
            printed(&[("outer_wall_filament", "3")], &tower[..1]),
            [1, 3]
        );
    }

    /// A change at a layer to a filament the print has not is one to its
    /// first, and one that is passed by counts for nothing.
    #[test]
    fn a_change_at_a_layer_counts_where_it_is_made() {
        let changed = |mode, extruder| {
            let mut loaded = cube(&[], &[]);
            loaded.custom_gcode = Some(edge_3mf::CustomGcode {
                mode: Some(mode),
                items: vec![edge_3mf::CustomItem {
                    print_z: 1.0,
                    kind: edge_3mf::CustomKind::ToolChange,
                    extruder,
                    color: String::new(),
                    extra: String::new(),
                    gcode: String::new(),
                }],
            });
            loaded
        };
        let mode = edge_3mf::CustomMode::MultiAsSingle;
        assert_eq!(used(&changed(mode, 2), &set(&[])).unwrap(), [1, 2]);
        let other = edge_3mf::CustomMode::MultiExtruder;
        assert_eq!(used(&changed(other, 2), &set(&[])).unwrap(), [1]);
        let mut past = changed(mode, 9);
        renumber_loaded(&mut past, &[2, 0]);
        assert_eq!(past.custom_gcode.unwrap().items[0].extruder, 3);
    }

    #[test]
    fn two_filaments_on_one_tool_need_the_same_flow_and_tools_of_their_own() {
        let mut settings = u1(5, r#""2", "0", "0", "0", "0""#);
        let flows = ["Standard", "High Flow", "Standard", "Standard"].map(str::to_owned);
        let said = |settings: &Settings, used: &[usize]| {
            output_tools(settings, used, &mut Vec::new()).map_err(|error| error.to_string())
        };
        assert_eq!(said(&settings, &[1, 2]), Ok(None));
        let more = said(&settings, &[1, 2, 5]).unwrap_err();
        assert!(
            more.contains("filament 5 has no nozzle of its own"),
            "{more}"
        );
        settings.insert("nozzle_volume_type", Value::Many(flows.to_vec()));
        let unlike = said(&settings, &[1, 2]).unwrap_err();
        assert!(unlike.contains("different sizes or flows"), "{unlike}");
    }

    /// Lists shorter than there are filaments go along by what the
    /// filaments past their end read.
    #[test]
    fn short_lists_go_with_the_filaments() {
        let mut settings = set(&[("support_filament", "9"), ("top_surface_filament", "9")]);
        let many = |values: &[&str]| Value::Many(values.iter().map(|v| (*v).to_owned()).collect());
        settings.insert("filament_settings_id", many(&["a", "b"]));
        settings.insert("filament_z_offset", many(&["0.1", "0.2"]));
        settings.insert("filament_flow_ratio", many(&["0.98"]));
        renumber(&mut settings, &[3, 1, 2, 0]);
        let texts = |key: &str| settings.texts(key).unwrap().join(",");
        assert_eq!(texts("filament_z_offset"), "0.1,0.2,0.1,0.1");
        assert_eq!(texts("filament_settings_id"), "a,b,a,a");
        assert_eq!(texts("filament_flow_ratio"), "0.98");
        // Filaments the print has not: the first for supports, none for a
        // surface.
        assert_eq!(settings.text("support_filament"), Some("4"));
        assert_eq!(settings.text("top_surface_filament"), Some("0"));
    }
}
