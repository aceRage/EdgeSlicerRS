//! One value per filament and one per extruder, from presets that keep a
//! value per flow variant or per nozzle variant.
//!
//! How the reference turns a printer, a process and N filament presets into
//! the flat settings a print uses (PresetBundle.cpp `full_fff_config`,
//! Snapmaker_Orca.cpp's named-preset path, PrintConfig.cpp `get_config_idx`
//! and `resolve_printer_extruder_variants`, PresetFlowVariant.cpp,
//! BambuFlowSupport.cpp):
//!
//! - **Filament presets.** A filament preset holds one filament. Most of its
//!   lists have one entry, but the 39 flow-variant settings
//!   ([`FILAMENT_FLOW_VARIANT_KEYS`]: temperatures, flow ratio, limits of
//!   flow and speed, fan speeds, the retraction overrides, ramming, speeds
//!   over overhangs) may hold one entry per flow variant, in the order `filament_flow_support` names them
//!   (`["standard", "high_flow"]` on most of the U1's Snapmaker presets). A
//!   Bambu preset says the same with `filament_extruder_variant`
//!   (`["Direct Drive Standard", "Direct Drive High Flow", ...]`); when its
//!   `filament_flow_support` is left as it was and it has two volumetric
//!   speeds, the reference takes it as `["standard", "high_flow"]`
//!   (`BambuFlowSupport::derive`, at preset load). Other lists may carry
//!   further entries too (a Bambu preset's `filament_extruder_variant`);
//!   nothing reads past the first.
//! - **Which entry.** Each filament has a flow type, `filament_volume_type`
//!   (one per filament, `standard` unless the person chose high flow;
//!   standard past the list's end). A flow-variant setting is read at the
//!   position of that type in the filament's own `filament_flow_support`,
//!   the first when the type is not there; past a list's end, and for a
//!   `nil` there over a value in the first, the first entry. Every other
//!   list is read at its first entry. A setting that is not a list comes from
//!   filament 1.
//! - **The flat list.** The reference's application packs each filament's
//!   flow variants side by side (`filament_flow_step_size` long each) and
//!   picks the entry when it reads; its command line, given presets by name,
//!   writes one entry per filament, the first (Snapmaker_Orca.cpp, the
//!   `set_at(opt_vec_src, filament_index-1, 0)` of its filament loop), so
//!   it prints a filament set to high flow at its standard values and
//!   leaves a project's longer lists' tails in place. That is not followed:
//!   a filament at high flow reads its high-flow entry here, as in the
//!   application. Both read the same value for a standard filament. Here every list is made one entry per filament, in
//!   filament order, holding the entry that filament reads, so everything
//!   downstream (and what is set for one filament alone) indexes it by
//!   filament. `filament_flow_support` becomes the variant each filament
//!   reads, and `filament_flow_step_size` goes, which together read back the
//!   same under the reference's own rule.
//! - **Printer presets.** Per extruder lists have one entry per extruder,
//!   except on a printer laid out per (extruder, nozzle variant)
//!   (`printer_extruder_id` / `printer_extruder_variant`, Bambu's H2D: seven
//!   slots for two extruders). Its 20 retraction settings
//!   ([`PRINTER_EXTRUDER_VARIANT_KEYS`]) hold a value per slot, and each
//!   extruder reads the slot of its own variant: `extruder_type` and
//!   `nozzle_volume_type` ("Direct Drive Standard"), its first slot when it
//!   has no such variant. Other slot lists (`nozzle_volume`,
//!   `hotend_heating_rate`) are left as they are.
//! - **Process presets** keep their own per-variant lists: one entry per
//!   flow mode (`process_flow_support`, the U1's), or per extruder and
//!   nozzle variant (`print_extruder_id` / `print_extruder_variant`,
//!   Bambu's H2D and H2C). Which one a filament reads is [`process_entry`];
//!   the file lists them whole.

use std::borrow::Cow;
use std::collections::BTreeMap;

use crate::{Settings, Value};

/// PrintConfig.cpp `filament_flow_variant_options`.
pub const FILAMENT_FLOW_VARIANT_KEYS: [&str; 39] = [
    "filament_flow_ratio",
    "enable_pressure_advance",
    "pressure_advance",
    "nozzle_temperature_initial_layer",
    "nozzle_temperature",
    "filament_max_volumetric_speed",
    "filament_max_print_speed",
    "filament_adaptive_flow_table",
    "filament_adaptive_volumetric_speed",
    "volumetric_speed_coefficients",
    "fan_min_speed",
    "fan_max_speed",
    "additional_cooling_fan_speed",
    "filament_retraction_length",
    "filament_retraction_speed",
    "filament_deretraction_speed",
    "filament_z_hop_types",
    "filament_wipe_distance",
    "filament_retract_length_toolchange",
    "filament_multitool_ramming",
    "filament_multitool_ramming_volume",
    "filament_multitool_ramming_flow",
    "filament_minimal_purge_on_wipe_tower",
    "filament_flush_volumetric_speed",
    "filament_flush_temp",
    "filament_flush_temp_fast",
    "filament_cooling_before_tower",
    "filament_ramming_travel_time",
    "filament_ramming_travel_time_nc",
    "filament_ramming_volumetric_speed",
    "filament_ramming_volumetric_speed_nc",
    "override_process_overhang_speed",
    "filament_enable_overhang_speed",
    "filament_overhang_1_4_speed",
    "filament_overhang_2_4_speed",
    "filament_overhang_3_4_speed",
    "filament_overhang_4_4_speed",
    "filament_overhang_totally_speed",
    "filament_bridge_speed",
];

/// PrintConfig.cpp `is_printer_extruder_variant_option`.
pub const PRINTER_EXTRUDER_VARIANT_KEYS: [&str; 20] = [
    "retraction_length",
    "z_hop",
    "travel_slope",
    "retract_lift_above",
    "retract_lift_below",
    "retract_lift_enforce",
    "z_hop_types",
    "retraction_speed",
    "deretraction_speed",
    "retraction_minimum_travel",
    "retract_when_changing_layer",
    "wipe",
    "wipe_distance",
    "retract_before_wipe",
    "retract_after_wipe",
    "retract_length_toolchange",
    "retract_restart_extra",
    "retract_restart_extra_toolchange",
    "long_retractions_when_cut",
    "retraction_distances_when_cut",
];

/// Lists that name what a preset suits rather than describe a filament;
/// the reference leaves them out of the per-filament lists.
const NOT_PER_FILAMENT: [&str; 2] = ["compatible_printers", "compatible_prints"];

/// The flow a filament prints at (`filament_volume_type`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Flow {
    #[default]
    Standard,
    HighFlow,
}

impl Flow {
    /// The name `filament_volume_type` and `filament_flow_support` use.
    pub fn name(self) -> &'static str {
        match self {
            Self::Standard => "standard",
            Self::HighFlow => "high_flow",
        }
    }

    /// Each filament's flow from a `filament_volume_type` list.
    pub fn list(texts: &[String]) -> Result<Vec<Self>, String> {
        texts
            .iter()
            .map(|text| match text.trim() {
                "standard" => Ok(Self::Standard),
                "high_flow" => Ok(Self::HighFlow),
                other => Err(format!(
                    "filament_volume_type holds \"{other}\", which is neither standard nor high_flow"
                )),
            })
            .collect()
    }
}

/// A preset's settings by name, read without noting anything as asked for
/// ([`Settings::noted_by`]): which entry is taken is not a read of the
/// setting, and the print notes what it reads of the result.
fn table(settings: &Settings) -> BTreeMap<&str, &Value> {
    settings.iter().collect()
}

fn entries<'a>(table: &BTreeMap<&str, &'a Value>, key: &str) -> Option<&'a [String]> {
    Some(match table.get(key)? {
        Value::One(text) => std::slice::from_ref(text),
        Value::Many(texts) => texts,
    })
}

/// The flow variants a filament preset has values for, in the order its
/// flow-variant lists hold them (PresetFlowVariant.cpp, and
/// BambuFlowSupport.cpp `derive` for a Bambu preset that says it by
/// `filament_extruder_variant`).
fn flow_support(preset: &BTreeMap<&str, &Value>) -> Vec<String> {
    let own = entries(preset, "filament_flow_support")
        .filter(|support| !support.is_empty())
        .map(<[String]>::to_vec);
    let unauthored = own.as_deref().is_none_or(|support| support == ["standard"]);
    if unauthored {
        let names = entries(preset, "filament_extruder_variant").unwrap_or(&[]);
        let speeds = entries(preset, "filament_max_volumetric_speed").map_or(0, <[String]>::len);
        if standard_then_high_flow(names) && speeds >= 2 {
            return vec!["standard".into(), "high_flow".into()];
        }
    }
    own.unwrap_or_else(|| vec!["standard".into()])
}

/// The flows a filament preset has values for (`filament_flow_support`), in
/// the order its flow-variant lists hold them.
pub fn flows_of(filament: &Settings) -> Vec<String> {
    flow_support(&table(filament))
}

/// BambuFlowSupport.cpp `variant_names_standard_high_flow`: "<type>
/// Standard" then "<type> High Flow", where a TPU or E3D high-flow nozzle
/// is a variant of its own.
fn standard_then_high_flow(names: &[String]) -> bool {
    let [standard, high, ..] = names else {
        return false;
    };
    let (Some(kind), Some(high_kind)) = (
        standard.strip_suffix(" Standard"),
        high.strip_suffix(" High Flow"),
    ) else {
        return false;
    };
    let qualified = |kind: &str| {
        kind.ends_with(" TPU") || kind.ends_with(" E3D") || kind == "TPU" || kind == "E3D"
    };
    !kind.is_empty() && kind == high_kind && !qualified(high_kind)
}

/// The entry a filament reads of a list holding one per flow variant, the
/// variant being at `index` (PresetFlowVariant.cpp
/// `compose_filament_flow_variant_segment`): the first past the list's end,
/// and the first over a `nil` when the first is not `nil`.
fn variant_entry(list: &[String], index: usize) -> Option<&String> {
    let first = list.first()?;
    match list.get(index) {
        Some(value) if value == "nil" && first != "nil" => Some(first),
        Some(value) => Some(value),
        None => Some(first),
    }
}

/// The settings `count` filaments print with, from a preset for each
/// (`presets[n]` for filament n + 1, the last for any past the end) and the
/// flow each prints at (`flows[n]`, standard past the end): every list one
/// entry per filament, as the module says. Also what the person should be
/// told: a filament set to high flow whose preset has no high-flow values.
pub fn for_filaments(
    presets: &[(&str, &Settings)],
    count: usize,
    flows: &[Flow],
) -> (Settings, Vec<String>) {
    let Some(&(_, first)) = presets.first() else {
        return (Settings::default(), Vec::new());
    };
    let tables: Vec<BTreeMap<&str, &Value>> =
        presets.iter().map(|(_, preset)| table(preset)).collect();
    let supports: Vec<Vec<String>> = tables.iter().map(flow_support).collect();
    let preset_of = |filament: usize| filament.min(presets.len() - 1);
    let flow_of = |filament: usize| flows.get(filament).copied().unwrap_or_default();
    let mut notes = Vec::new();
    // Where in its preset's lists each filament's flow variant is: the
    // first when the preset has none of that flow (PrintConfig.cpp
    // `flow_variant_index`), which the reference reports
    // (BambuFlowSupport.cpp `filaments_without_high_flow_column`).
    let variant: Vec<usize> = (0..count)
        .map(|filament| {
            let flow = flow_of(filament);
            let support = &supports[preset_of(filament)];
            support
                .iter()
                .position(|name| name == flow.name())
                .unwrap_or_else(|| {
                    notes.push(format!(
                        "filament {} is set to print at {}, which its preset \"{}\" has no values for; its {} values are used",
                        filament + 1,
                        flow.name(),
                        presets[preset_of(filament)].0,
                        support.first().map_or("standard", String::as_str),
                    ));
                    0
                })
        })
        .collect();

    let mut merged = first.clone();
    // Every list any of the presets has, so a filament whose preset has a
    // setting the first lacks keeps its own value. A filament's setting is
    // a list also where a preset writes the one entry by itself (as the
    // Creality ones do their `filament_diameter`).
    let listed = |key: &str, value: &Value| {
        matches!(value, Value::Many(_)) || (count > 1 && crate::filaments::is_per_filament(key))
    };
    let mut lists: Vec<&str> = tables
        .iter()
        .flat_map(|table| {
            table
                .iter()
                .filter(|(key, value)| listed(key, value))
                .map(|(key, _)| *key)
        })
        .filter(|key| !NOT_PER_FILAMENT.contains(key))
        .collect();
    lists.sort_unstable();
    lists.dedup();
    for key in lists {
        // A setting that is one value in the first preset stays its value.
        if (tables[0].get(key)).is_some_and(|value| !listed(key, value)) {
            continue;
        }
        let flow_variant = FILAMENT_FLOW_VARIANT_KEYS.contains(&key);
        let values = (0..count)
            .map(|filament| {
                let preset = preset_of(filament);
                if key == "filament_flow_support" {
                    return supports[preset][variant[filament]].clone();
                }
                let index = if flow_variant { variant[filament] } else { 0 };
                match entries(&tables[preset], key).and_then(|list| variant_entry(list, index)) {
                    Some(value) => value.clone(),
                    // A preset without the setting has the reference's
                    // default for it, as every preset the reference loads
                    // is completed with them (Preset.cpp `normalize`).
                    None => crate::reference_defaults()
                        .texts(key)
                        .and_then(<[String]>::first)
                        .or_else(|| tables.iter().find_map(|table| entries(table, key)?.first()))
                        .cloned()
                        .unwrap_or_default(),
                }
            })
            .collect();
        merged.insert(key, Value::Many(values));
    }
    // The variant each filament reads, also for presets that name none.
    let read = (0..count).map(|filament| supports[preset_of(filament)][variant[filament]].clone());
    merged.insert("filament_flow_support", Value::Many(read.collect()));
    merged.remove("filament_flow_step_size");
    (merged, notes)
}

/// Makes a project's filament lists packed per flow variant one entry per
/// filament: a project the reference's application saved holds each
/// filament's variants side by side, `filament_flow_step_size[n]` of them
/// for filament n + 1 (PresetBundle.cpp `full_fff_config`), and is read by
/// PrintConfig.cpp `get_config_idx`. Settings whose step sizes are all 1
/// are one entry per filament already and are left exactly as they are.
pub fn unpack_flow_variants(settings: &mut Settings, flows: &[Flow]) {
    let steps: Vec<usize> = match settings
        .iter()
        .find(|(key, _)| *key == "filament_flow_step_size")
    {
        Some((_, Value::Many(steps))) => steps
            .iter()
            .map(|step| step.trim().parse::<usize>().unwrap_or(1).max(1))
            .collect(),
        Some((_, Value::One(step))) => vec![step.trim().parse::<usize>().unwrap_or(1).max(1)],
        None => return,
    };
    if steps.iter().all(|step| *step == 1) {
        return;
    }
    let count = steps.len();
    let starts: Vec<usize> = steps
        .iter()
        .scan(0, |start, step| {
            let this = *start;
            *start += step;
            Some(this)
        })
        .collect();
    let support: Vec<String> = settings
        .iter()
        .find(|(key, _)| *key == "filament_flow_support")
        .map(|(_, value)| match value {
            Value::One(text) => vec![text.clone()],
            Value::Many(texts) => texts.clone(),
        })
        .unwrap_or_default();
    // PrintConfig.cpp `get_config_idx`, Filament: the filament's segment,
    // at its flow's place there, the segment's start when it is not there.
    let index: Vec<usize> = (0..count)
        .map(|filament| {
            let flow = flows.get(filament).copied().unwrap_or_default();
            (0..steps[filament])
                .map(|at| starts[filament] + at)
                .find(|at| support.get(*at).is_some_and(|name| name == flow.name()))
                .unwrap_or(starts[filament])
        })
        .collect();
    let keys = FILAMENT_FLOW_VARIANT_KEYS
        .iter()
        .copied()
        .chain(["filament_flow_support"]);
    for key in keys {
        let Some((_, Value::Many(packed))) = settings.iter().find(|(name, _)| *name == key) else {
            continue;
        };
        // As many as there are filaments is one for each already: saved
        // before the setting had an entry per flow.
        if packed.is_empty() || packed.len() == count {
            continue;
        }
        let packed = packed.clone();
        let values = index
            .iter()
            .map(|at| packed.get(*at).unwrap_or(&packed[packed.len() - 1]).clone())
            .collect();
        settings.insert(key, Value::Many(values));
    }
    settings.remove("filament_flow_step_size");
}

/// Makes the filament lists of a project Bambu Studio saved one entry per
/// filament: it holds each filament's values for every kind of nozzle side
/// by side, `filament_self_index` naming the filament of each and
/// `filament_extruder_variant` the kind of nozzle. A filament reads the
/// entry of its flow, its first where it has none, and what does not go by
/// flow at its first. Lists of another length are left as they are.
///
/// Not as the reference, which has no reading of this layout: its command
/// line takes entry n for filament n whatever the entry is of
/// (PrintConfig.cpp `get_config_idx` without `filament_flow_step_size`), and
/// its application the same (PresetBundle.cpp `load_config_file_config`,
/// `set_at(other_opt, 0, i)`) until it puts back the installed preset's
/// value of each setting the project does not list as changed
/// (`different_settings_to_system`). So what the application prints an
/// unchanged setting with is what is read here; a changed one it reads at
/// the wrong entry.
pub fn unpack_nozzle_variants(settings: &mut Settings, flows: &[Flow]) {
    let Some(slots) = crate::filaments::nozzle_slots(settings) else {
        return;
    };
    let count = slots.len();
    let size: usize = slots.iter().map(Vec::len).sum();
    let table = table(settings);
    let variants = entries(&table, VARIANT).unwrap_or(&[]);
    let firsts: Vec<usize> = slots.iter().map(|own| own[0]).collect();
    let own: Vec<usize> = (slots.iter().enumerate())
        .map(|(filament, slots)| {
            let flow = flows.get(filament).copied().unwrap_or_default();
            (slots.iter().copied())
                .find(|slot| flow_mode(variants[*slot].trim()) == Some(flow.name()))
                .unwrap_or(slots[0])
        })
        .collect();
    let unpacked: Vec<(String, Value)> = (table.iter())
        .filter(|(key, _)| crate::filaments::is_per_filament(key))
        .filter_map(|(key, value)| match value {
            Value::Many(packed) if packed.len() == size => Some((*key, packed)),
            _ => None,
        })
        .map(|(key, packed)| {
            let by_flow = FILAMENT_FLOW_VARIANT_KEYS.contains(&key) || key == VARIANT;
            let values = (0..count)
                .map(|filament| match by_flow {
                    // Nothing said for a flow is as at the first
                    // ([`variant_entry`]).
                    true if packed[own[filament]] != "nil" => packed[own[filament]].clone(),
                    _ => packed[firsts[filament]].clone(),
                })
                .collect();
            (key.to_owned(), Value::Many(values))
        })
        .collect();
    drop(table);
    for (key, value) in unpacked {
        settings.insert(&key, value);
    }
    let own = (1..=count).map(|filament| filament.to_string());
    settings.insert("filament_self_index", Value::Many(own.collect()));
}

/// The setting that names the kind of nozzle each of a filament's values
/// is for.
const VARIANT: &str = "filament_extruder_variant";

/// Whether a printer's extruders leave Standard and High Flow to choose
/// from, by the kinds of nozzle each can take (`extruder_variant_list`):
/// Bambu's do, but for one with a Bowden extruder, which stays at Standard
/// (BambuFlowSupport.cpp `printer_variants_offer_high_flow`).
pub fn offers_high_flow(lists: &[String]) -> bool {
    let has =
        |list: &str, wanted: &dyn Fn(&str) -> bool| list.split(',').any(|kind| wanted(kind.trim()));
    let bowden = |list: &String| has(list, &|kind| kind.starts_with("Bowden"));
    let both = |list: &String| {
        has(list, &|kind| kind == "Direct Drive Standard")
            && has(list, &|kind| kind == "Direct Drive High Flow")
    };
    !lists.iter().any(bowden) && lists.iter().any(both)
}

/// Whether extruder `extruder` (from 0) is a Bowden, as an X2D's second is:
/// where `extruder_type` or the first of its `extruder_variant_list` says
/// so (PrintConfig.cpp `resolved_extruder_types`). The reference drops the
/// former as it reads a project, so one it saved has the list alone.
pub fn is_bowden<'a>(texts: impl Fn(&str) -> &'a [String], extruder: usize) -> bool {
    let word = |key: &str| texts(key).get(extruder).map(|word| word.trim());
    word("extruder_type") == Some("Bowden")
        || word("extruder_variant_list").is_some_and(|list| list.starts_with("Bowden"))
}

/// What a change to another filament cools the nozzle before the prime
/// tower beyond `filament_cooling_before_tower`, in °C: 10 where a filament
/// switcher (`has_filament_switcher`) feeds extruders of two kinds, as an
/// X2D's, for Bambu's tower alone (PrintConfig.cpp
/// `filament_cooling_before_tower_at`, `has_mixed_extruder_types`).
pub fn switcher_cooling<'a>(
    switcher: bool,
    texts: impl Fn(&str) -> &'a [String],
    extruders: usize,
) -> f64 {
    let bowden = |at| is_bowden(&texts, at);
    match switcher && (1..extruders).any(|at| bowden(at) != bowden(0)) {
        true => 10.0,
        false => 0.0,
    }
}

/// The variant extruder `extruder` (from 0) prints with, as printer presets
/// name it: "Direct Drive Standard". A hybrid nozzle is no variant of its
/// own.
fn extruder_variant<'a>(texts: impl Fn(&str) -> &'a [String], extruder: usize) -> String {
    let kind = match is_bowden(&texts, extruder) {
        true => "Bowden",
        false => "Direct Drive",
    };
    let volume = texts("nozzle_volume_type").get(extruder);
    let volume = match volume.map(|word| word.trim()) {
        None | Some("Hybrid") | Some("") => "Standard",
        Some(volume) => volume,
    };
    format!("{kind} {volume}")
}

/// Where in a printer list of `count` entries laid out per (extruder,
/// nozzle variant) the value of `extruder` (from 0) is: at its own
/// variant's, else at its first (PreCoolingInjector.cpp
/// `extruder_variant_value`, PrintConfig.cpp
/// `printer_extruder_variant_slot`). A list of another length is laid out
/// per extruder; past its end the last entry goes on. `texts` gives a
/// setting's entries, none where it is not set.
///
/// The H2C's `hotend_cooling_rate` is 1.6, 1.6, 1.6, 3.4, 3.4: the right
/// extruder's is 3.4, not the second entry.
pub fn extruder_entry<'a>(
    texts: impl Fn(&str) -> &'a [String],
    count: usize,
    extruder: usize,
) -> usize {
    let (ids, variants) = (
        texts("printer_extruder_id"),
        texts("printer_extruder_variant"),
    );
    if ids.len() == count && variants.len() == count {
        let wanted = extruder_variant(&texts, extruder);
        let own = |slot: &usize| ids[*slot].trim().parse() == Ok(extruder + 1);
        let found = (0..count)
            .filter(own)
            .find(|slot| variants[*slot].trim() == wanted)
            .or_else(|| (0..count).find(own));
        if let Some(slot) = found {
            return slot;
        }
    }
    extruder.min(count.saturating_sub(1))
}

/// Makes a printer's lists laid out per (extruder, nozzle variant) one
/// entry per extruder, each extruder's own variant's (PrintConfig.cpp
/// `resolve_printer_extruder_variants`, `printer_extruder_variant_slot`).
/// Returns what the person should be told: an extruder whose variant the
/// printer has no values for.
///
/// The reference differs on Bambu's grouping printers (H2D, H2C, X2D:
/// `support_different_extruders`), where it takes slot `e` for extruder
/// `e` whatever the slots are (PrintConfig.cpp
/// `printer_extruder_variant_sources`), so the H2D's right extruder reads
/// the left one's High Flow slot. Here every printer's extruder reads its
/// own slot. The shipped H2D presets hold the same retraction values in
/// every slot, so nothing printed differs by it.
pub fn for_extruders(settings: &mut Settings) -> Vec<String> {
    let mut notes = Vec::new();
    let table = table(settings);
    let texts = |key: &str| entries(&table, key).unwrap_or(&[]);
    let single = texts("single_extruder_multi_material");
    if single.first().is_none_or(|single| single.trim() != "0") {
        return notes;
    }
    let (ids, variants) = (
        texts("printer_extruder_id"),
        texts("printer_extruder_variant"),
    );
    if ids.is_empty() || ids.len() != variants.len() {
        return notes;
    }
    // printer_extruder_variant_slots: the slots of extruder 1, then 2...
    let mut slots: Vec<Vec<usize>> = Vec::new();
    for (slot, id) in ids.iter().enumerate() {
        let Ok(id) = id.trim().parse::<usize>() else {
            return notes;
        };
        if id == slots.len() + 1 {
            slots.push(Vec::new());
        } else if id != slots.len() {
            return notes;
        }
        slots.last_mut().expect("an extruder is open").push(slot);
    }
    if slots.len() == ids.len() {
        return notes;
    }
    if texts("nozzle_diameter").len() != slots.len() {
        notes.push(format!(
            "the printer's retraction settings are given for {} extruders' nozzle variants but it has {} nozzles; they are read as they are",
            slots.len(),
            texts("nozzle_diameter").len()
        ));
        return notes;
    }
    let sources: Vec<usize> = slots
        .iter()
        .enumerate()
        .map(|(extruder, own)| {
            let wanted = extruder_variant(texts, extruder);
            own.iter()
                .copied()
                .find(|slot| variants[*slot] == wanted)
                .unwrap_or_else(|| {
                    notes.push(format!(
                        "extruder {} is a \"{wanted}\", which the printer has no retraction values for; those of its \"{}\" are used",
                        extruder + 1,
                        variants[own[0]]
                    ));
                    own[0]
                })
        })
        .collect();
    let resolved: Vec<(&str, Vec<String>)> = PRINTER_EXTRUDER_VARIANT_KEYS
        .iter()
        .filter_map(|key| match table.get(key) {
            Some(Value::Many(list)) if list.len() == ids.len() => Some((
                *key,
                sources.iter().map(|slot| list[*slot].clone()).collect(),
            )),
            _ => None,
        })
        .collect();
    for (key, values) in resolved {
        settings.insert(key, Value::Many(values));
    }
    notes
}

/// PrintConfig.cpp `per_nozzle_process_options`: `process_flow_variant_options`
/// but the four read once for the whole print
/// ([`PRINT_WIDE_PROCESS_KEYS`]).
pub const PER_NOZZLE_PROCESS_KEYS: [&str; 55] = [
    "outer_wall_speed",
    "inner_wall_speed",
    "sparse_infill_speed",
    "internal_solid_infill_speed",
    "top_surface_speed",
    "gap_infill_speed",
    "bridge_speed",
    "internal_bridge_speed",
    "wave_bridge_speed",
    "ironing_speed",
    "small_perimeter_speed",
    "small_perimeter_threshold",
    "support_speed",
    "small_support_perimeter_speed",
    "small_support_perimeter_threshold",
    "support_interface_speed",
    "initial_layer_speed",
    "initial_layer_infill_speed",
    "initial_layer_travel_speed",
    "travel_speed",
    "overhang_1_4_speed",
    "overhang_2_4_speed",
    "overhang_3_4_speed",
    "overhang_4_4_speed",
    "overhang_totally_speed",
    "enable_overhang_speed",
    "enable_height_slowdown",
    "slowdown_start_height",
    "slowdown_start_speed",
    "slowdown_start_acc",
    "slowdown_end_height",
    "slowdown_end_speed",
    "slowdown_end_acc",
    "slowdown_for_curled_perimeters",
    "default_acceleration",
    "outer_wall_acceleration",
    "inner_wall_acceleration",
    "top_surface_acceleration",
    "initial_layer_acceleration",
    "bridge_acceleration",
    "overhang_ramp_acceleration",
    "travel_acceleration",
    "initial_layer_travel_acceleration",
    "sparse_infill_acceleration",
    "internal_solid_infill_acceleration",
    "accel_to_decel_enable",
    "accel_to_decel_factor",
    "default_jerk",
    "outer_wall_jerk",
    "inner_wall_jerk",
    "infill_jerk",
    "top_surface_jerk",
    "initial_layer_jerk",
    "travel_jerk",
    "default_junction_deviation",
];

/// The process's per-variant settings the reference reads at the first
/// entry whatever prints.
pub const PRINT_WIDE_PROCESS_KEYS: [&str; 4] = [
    "slow_down_layers",
    "max_volumetric_extrusion_rate_slope",
    "max_volumetric_extrusion_rate_slope_segment_length",
    "extrusion_rate_smoothing_external_perimeter_only",
];

/// The nozzle a process slot's variant names is of this flow mode
/// (PrintConfig.cpp `process_variant_flow_mode`).
fn flow_mode(variant: &str) -> Option<&'static str> {
    let nozzle = (["Direct Drive ", "Bowden "].iter())
        .find_map(|drive| variant.strip_prefix(drive))
        .unwrap_or("");
    match nozzle {
        "Standard" => Some("standard"),
        "High Flow" => Some("high_flow"),
        _ => None,
    }
}

/// The nozzle size each place of the process's layout is for
/// (`print_extruder_nozzle_diameter`), 0 for any; None unless some place is
/// for one (ToolSlots.cpp `process_has_diameter_slots`).
pub fn place_sizes(settings: &Settings) -> Option<Vec<f64>> {
    let places = settings.texts("print_extruder_id")?.len();
    let sizes: Vec<f64> = (settings.texts("print_extruder_nozzle_diameter")?.iter())
        .map(|size| size.trim().parse().unwrap_or(0.0))
        .collect();
    (sizes.len() == places && sizes.iter().any(|size| *size > 0.0)).then_some(sizes)
}

/// Whether the process's values are read by tool, flow and nozzle size
/// ([`place_for`]): a process with values for a size, or a printer that asks
/// for it (`tool_slot_model`; ToolSlots.cpp `tool_slot_model_active`).
pub fn reads_by_tool(settings: &Settings) -> bool {
    if place_sizes(settings).is_some() {
        return true;
    }
    let places = |key: &str| settings.texts(key).map_or(0, <[String]>::len);
    settings.flag("tool_slot_model").ok().flatten() == Some(true)
        && places("print_extruder_id") > 0
        && places("print_extruder_id") == places("print_extruder_variant")
}

/// The place in the process's layout that fits a nozzle best, if one does:
/// `tool` from 0, `size` in mm, `mode` its flow (ToolSlots.cpp
/// `match_tool_slot`). The tool's own place goes before one of its size, and
/// that before one of its flow.
pub fn place_for(settings: &Settings, tool: usize, size: f64, mode: &str) -> Option<usize> {
    let texts = |key: &str| settings.texts(key).unwrap_or_default();
    let (ids, variants) = (texts("print_extruder_id"), texts("print_extruder_variant"));
    if ids.len() != variants.len() {
        return None;
    }
    let sizes = place_sizes(settings);
    let mut best: Option<(usize, usize)> = None;
    for (place, (id, variant)) in ids.iter().zip(variants).enumerate() {
        let id: usize = id.trim().parse().unwrap_or(0);
        let own = sizes.as_ref().map_or(0.0, |sizes| sizes[place]);
        if (id != 0 && id != tool + 1) || (own > 0.0 && (own - size).abs() >= 0.001) {
            continue;
        }
        let score = 8 * usize::from(id != 0)
            + 4 * usize::from(own > 0.0)
            + match flow_mode(variant) {
                Some(own) if own == mode => 2,
                Some(_) => 0,
                None => 1,
            };
        if best.is_none_or(|(so_far, _)| score > so_far) {
            best = Some((score, place));
        }
    }
    best.map(|(_, place)| place)
}

/// The extruder, from 0, a filament (from 0) prints from and whose process
/// values it reads
/// (PrintConfig.cpp `process_extruder_for_filament`).
pub fn process_extruder(settings: &Settings, extruders: usize, filament: usize) -> usize {
    let at = |key: &str| {
        (settings
            .texts(key)?
            .get(filament)?
            .trim()
            .parse::<usize>()
            .ok())
        .filter(|extruder| (1..=extruders).contains(extruder))
        .map(|extruder| extruder - 1)
    };
    if let Some(assigned) = at("filament_nozzle_assignment") {
        return assigned;
    }
    let filaments = settings
        .texts("filament_diameter")
        .map_or(0, <[String]>::len);
    // `is_bambu_grouping_machine`: at most two extruders with more than
    // one nozzle variant between them.
    let grouping = || {
        let mut names = (settings.texts("extruder_variant_list").unwrap_or_default())
            .iter()
            .take(extruders)
            .flat_map(|list| list.split(','))
            .filter(|name| !name.is_empty());
        let first = names.next();
        extruders <= 2 && names.any(|name| Some(name) != first)
    };
    if (filaments > extruders || grouping())
        && let Some(mapped) = at("filament_map")
    {
        return mapped;
    }
    if filament < extruders { filament } else { 0 }
}

/// Which of a process setting's `size` entries a filament (from 0) reads:
/// PrintConfig.cpp `process_config_idx`. That of its flow mode
/// (`filament_volume_type` among `process_flow_support`), the first where
/// the process does not say or the filament prints at standard flow; what
/// kind of nozzle the printer has fitted (`nozzle_volume_type`) plays no
/// part. Where the extruders have values of their own
/// (`process_extruder_values`), the one of that mode among its extruder's,
/// and where they are read by tool and size ([`reads_by_tool`]) the one that
/// fits its extruder's nozzle best. A filament on a rack nozzle with a process of its own reads that one's
/// (`nozzle_filament_process_slot`).
pub fn process_entry(settings: &Settings, size: usize, filament: usize) -> usize {
    if size < 2 {
        return 0;
    }
    let texts = |key: &str| settings.texts(key).unwrap_or_default();
    let (ids, variants) = (texts("print_extruder_id"), texts("print_extruder_variant"));
    if ids.len() == size
        && let Some(own) = (texts("nozzle_filament_process_slot").get(filament))
            .and_then(|slot| slot.trim().parse::<usize>().ok())
        && own < size
    {
        return own;
    }
    let mode = match texts("filament_volume_type")
        .get(filament)
        .map(|kind| kind.trim())
    {
        Some("high_flow") => "high_flow",
        _ => "standard",
    };
    let column = (texts("process_flow_support").iter())
        .position(|declared| declared == mode)
        // ConfigOptionVector::get_at.
        .filter(|column| *column < size)
        .unwrap_or(0);
    if ids.len() == size && reads_by_tool(settings) {
        // One size alone is already that of the nozzle asked about.
        let nozzles = texts("nozzle_diameter");
        let named = ids.iter().filter_map(|id| id.trim().parse().ok()).max();
        let extruders = nozzles.len().max(named.unwrap_or(0));
        let tool = process_extruder(settings, extruders, filament);
        let fitted =
            (nozzles.get(tool).or(nozzles.first())).and_then(|size| size.trim().parse().ok());
        if let Some(place) = place_for(settings, tool, fitted.unwrap_or(0.0), mode) {
            return place;
        }
    }
    let split = settings.flag("process_extruder_values").ok().flatten() == Some(true);
    if !split || ids.len() != size || variants.len() != size {
        return column;
    }
    // `process_extruder_variant_slots`: 1, 1, .., 2, .., n.
    let ids: Vec<usize> = (ids.iter())
        .map(|id| id.trim().parse().unwrap_or(0))
        .collect();
    let mut extruders = 0;
    for id in &ids {
        if *id == extruders + 1 {
            extruders += 1;
        } else if extruders == 0 || *id != extruders {
            return column;
        }
    }
    if extruders < 2 {
        return column;
    }
    let extruder = process_extruder(settings, extruders, filament) + 1;
    if ids[column] == extruder {
        return column;
    }
    let wanted = flow_mode(&variants[column]);
    let own = || (0..size).filter(|slot| ids[*slot] == extruder);
    own()
        .find(|slot| wanted.is_some() && flow_mode(&variants[*slot]) == wanted)
        .or_else(|| own().find(|slot| variants[*slot] == variants[column]))
        .or_else(|| own().next())
        .unwrap_or(column)
}

/// The settings with each per-variant process setting down to the value
/// this filament (from 0) reads.
pub fn process_for(settings: &Settings, filament: usize) -> Cow<'_, Settings> {
    let mut own = Cow::Borrowed(settings);
    let keys = (PER_NOZZLE_PROCESS_KEYS.iter().map(|key| (key, false)))
        .chain(PRINT_WIDE_PROCESS_KEYS.iter().map(|key| (key, true)));
    for (key, wide) in keys {
        if let Some(Value::Many(values)) = settings.get(key)
            && values.len() > 1
        {
            let entry = if wide {
                0
            } else {
                process_entry(settings, values.len(), filament)
            };
            own.to_mut().insert(*key, Value::One(values[entry].clone()));
        }
    }
    own
}

#[cfg(test)]
mod tests;
