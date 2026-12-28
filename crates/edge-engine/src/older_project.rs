//! A project opened in the window that was saved with other vendors'
//! profiles than the installed ones: what it holds of a preset is the
//! preset's as it was then, unless it says that the value was changed
//! (`different_settings_to_system`). The reference's window puts every
//! value that is not said to be changed back to the installed preset's,
//! says which, and offers to keep the project's (Preset.cpp
//! `load_external_preset`, PresetBundle.cpp `load_config_file_config`,
//! Plater.cpp `notify_project_value_resets`). Its command line does not, so
//! neither does a slice here: the window asks for it.
//!
//! Three things are left as the project has them, which the reference puts
//! right after its presets are loaded: how the lists by nozzle are laid out
//! (each entry takes the value of its own place in the preset's list), the
//! nozzles' own values where they print with processes of their own
//! (`process_extruder_values`), and where a printer is reached.

use std::path::Path;

use edge_config::{
    Kind, Settings, Value, preset_options, reference_defaults, unescaped, user::same, variants,
};

use crate::project_fill::{NOT_TAKEN, entries, find, laid_out, slots};

/// The settings of a project put back to one of its presets'.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Replaced {
    pub kind: Kind,
    /// From 1; none for the process and the printer.
    pub filament: Option<usize>,
    /// The preset the project names.
    pub preset: String,
    pub keys: Vec<String>,
}

/// Follows the preset without a word (Preset.cpp
/// `is_unreported_project_reset_key`): which printers a preset is for, what
/// it is called, and the pictures' sizes, which are written for the printer.
const NOT_SAID: [&str; 10] = [
    "compatible_printers",
    "compatible_printers_condition",
    "compatible_prints",
    "compatible_prints_condition",
    "inherits",
    "default_print_profile",
    "default_filament_profile",
    "filament_id",
    "thumbnails",
    "upward_compatible_machine",
];

/// Percentages that are written with their sign or without (`coPercent`); of
/// the others the sign tells a share from a length.
const PERCENT: [&str; 52] = [
    "accel_to_decel_factor",
    "adaptive_infill_interior_density",
    "bottom_surface_density",
    "bridge_density",
    "consistent_layer_time_auto_percentile",
    "consistent_layer_time_infill_density_max",
    "consistent_layer_time_max_slowdown",
    "consistent_layer_time_max_speedup",
    "consistent_layer_time_max_time_increase",
    "elefant_foot_layers_density",
    "filament_ironing_flow",
    "filament_shrink",
    "filament_shrinkage_compensation_z",
    "fuzzy_skin_ripple_offset",
    "infill_wall_overlap",
    "initial_layer_min_bead_width",
    "internal_bridge_density",
    "ironing_flow",
    "layer_time_speed_max_slowdown",
    "layer_time_speed_max_speedup",
    "layer_time_speed_max_time_increase",
    "layer_time_speed_max_variation",
    "min_bead_width",
    "min_even_wall_line_width",
    "min_feature_size",
    "min_odd_wall_line_width",
    "obj_retract_before_wipe",
    "overhang_shadow_distance",
    "overhang_shadow_speed_ratio",
    "prime_tower_infill_gap",
    "prime_tower_tail_speed_factor",
    "raft_first_layer_density",
    "retract_after_wipe",
    "retract_before_wipe",
    "scarf_overhang_threshold",
    "skeleton_infill_density",
    "skin_infill_density",
    "sparse_infill_density",
    "sparse_infill_smooth_factor",
    "stabilizer_infill_density",
    "support_ironing_flow",
    "support_small_pillar_diameter_percent",
    "thin_feature_line_width",
    "thin_feature_min_size",
    "top_bottom_infill_wall_overlap",
    "top_surface_density",
    "tree_support_top_rate",
    "under_top_infill_density",
    "wall_transition_filter_deviation",
    "wall_transition_length",
    "wipe_tower_extra_flow",
    "wipe_tower_extra_spacing",
];

/// Whether two values are the same for the reference, which compares them
/// read, not as they are written.
fn alike(key: &str, held: &Value, value: &Value) -> bool {
    if same(held, value) {
        return true;
    }
    // Points, "0.3x0.5" and "0.3,0.5", alone or one after the other; and
    // nothing, however it is written.
    let numbers = |value: &Value| -> Option<Vec<f64>> {
        let all = entries(value).join(",");
        let all = match PERCENT.contains(&key) {
            true => all.replace('%', ""),
            false => all,
        };
        (all.split([',', 'x']).map(str::trim))
            .filter(|part| !part.is_empty())
            .map(|part| part.parse().ok())
            .collect()
    };
    (numbers(held).zip(numbers(value))).is_some_and(|(held, value)| held == value)
}

/// Said by the project to be changed, or never listed by an older one that
/// changed it (PresetBundle.cpp l.5694).
fn is_listed(key: &str, listed: &[&str], kind: Kind) -> bool {
    listed.contains(&key)
        || kind == Kind::Process
            && match key {
                "prime_volume_mode" | "mixed_layering_shared_pass" => true,
                "top_surface_global_fill" => listed.contains(&"top_surface_pattern"),
                "bottom_surface_global_fill" => listed.contains(&"bottom_surface_pattern"),
                _ => false,
            }
}

/// Where each filament's entries are in a filament list of `len` entries;
/// none where the list is not laid out by filament.
fn places(project: &Settings, filaments: usize, len: usize) -> Option<Vec<Vec<usize>>> {
    if len == filaments {
        return Some((0..filaments).map(|at| vec![at]).collect());
    }
    if let Some(slots) = edge_config::filaments::nozzle_slots(project)
        && slots.iter().map(Vec::len).sum::<usize>() == len
    {
        return Some(slots);
    }
    let steps: Vec<usize> = (entries(project.unnoted("filament_flow_step_size")?).iter())
        .map(|step| step.trim().parse().unwrap_or(1).max(1))
        .collect();
    if steps.len() != filaments || steps.iter().sum::<usize>() != len {
        return None;
    }
    let mut next = 0..len;
    Some(
        (steps.iter())
            .map(|step| next.by_ref().take(*step).collect())
            .collect(),
    )
}

/// `list`, a preset's, as `count` entries of a project: a longer or a
/// shorter one says the same for the nozzles it does not name.
fn spread(list: &[String], count: usize) -> Vec<String> {
    (0..count)
        .filter_map(|at| list.get(at).or(list.first()).cloned())
        .collect()
}

/// Puts what `project` holds of the vendors' presets, and does not say was
/// changed, to what the installed presets have. A preset whose vendor's
/// profiles are the very ones it was saved with keeps the project's values.
fn caught_up(project: &Settings, profiles: &Path) -> (Settings, Vec<Replaced>) {
    let mut settings = project.clone();
    let mut replaced = Vec::new();
    let filaments = crate::regions::filaments_in(project);
    let whole = |key: &str| {
        (project.texts(key))
            .filter(|group| group.len() == filaments + 2)
            .unwrap_or_default()
    };
    let (parents, changed) = (
        whole("inherits_group"),
        whole("different_settings_to_system"),
    );
    let current = project.texts("profile_vendor_versions").unwrap_or_default();
    let own_processes = (project.text("process_extruder_values"))
        .is_some_and(|value| matches!(value, "1" | "true"));
    let named = |key: &str, at: usize| -> String {
        (project.unnoted(key).map(entries))
            .and_then(|names| names.get(at).cloned())
            .unwrap_or_default()
    };
    let parts = std::iter::once((Kind::Process, 0, named("print_settings_id", 0)))
        .chain((0..filaments).map(|at| (Kind::Filament, at + 1, named("filament_settings_id", at))))
        .chain([(
            Kind::Machine,
            filaments + 1,
            named("printer_settings_id", 0),
        )]);
    for (kind, at, preset) in parts {
        let parent = parents.get(at).filter(|parent| !parent.is_empty());
        let name = parent.unwrap_or(&preset).trim();
        if name.is_empty() {
            continue;
        }
        let Some((vendor, base)) = find(profiles, kind, name) else {
            continue;
        };
        let installed = format!("{}={}", vendor.name(), vendor.preset_version());
        if current.contains(&installed) {
            continue;
        }
        let listed: Vec<&str> = (changed.get(at).map_or("", String::as_str).split(';'))
            .map(|key| key.trim().trim_matches('"'))
            .collect();
        let of = if kind == Kind::Machine {
            "printer"
        } else {
            "print"
        };
        let (theirs, ours) = (slots(&base, of), slots(project, of));
        const FLOWS: &str = "process_flow_support";
        let other_flows = (project.unnoted(FLOWS).zip(base.unnoted(FLOWS)))
            .is_some_and(|(own, preset)| entries(own) != entries(preset));
        let mut keys = Vec::new();
        for key in preset_options(kind) {
            if NOT_TAKEN.contains(&key)
                || is_listed(key, &listed, kind)
                || matches!(
                    key,
                    FLOWS
                        | "filament_flow_support"
                        | "printer_flow_support"
                        | "filament_extruder_variant"
                        | "filament_self_index"
                )
            {
                continue;
            }
            // What a vendor's preset does not name is the reference's default.
            let theirs_or_default =
                (base.unnoted(key)).or_else(|| reference_defaults().unnoted(key));
            let (Some(held), Some(preset)) = (settings.unnoted(key), theirs_or_default) else {
                continue;
            };
            // Said by neither: it is the default for both.
            if base.unnoted(key).is_none() && entries(held).iter().all(|held| held == "nil") {
                continue;
            }
            let by_nozzle = match kind {
                Kind::Machine => variants::PRINTER_EXTRUDER_VARIANT_KEYS.contains(&key),
                Kind::Process => {
                    variants::PER_NOZZLE_PROCESS_KEYS.contains(&key)
                        || variants::PRINT_WIDE_PROCESS_KEYS.contains(&key)
                }
                _ => false,
            };
            if kind == Kind::Process && by_nozzle && (own_processes || other_flows) {
                continue;
            }
            let value = match (held, preset) {
                (Value::Many(list), theirs_all) if kind == Kind::Filament => {
                    let Some(places) = places(project, filaments, list.len()) else {
                        continue;
                    };
                    let mine = &places[at - 1];
                    let mut list = list.clone();
                    for (at, value) in mine.iter().zip(spread(&entries(theirs_all), mine.len())) {
                        list[*at] = value;
                    }
                    Value::Many(list)
                }
                (Value::Many(list), theirs_all) => {
                    let mut value = entries(theirs_all);
                    if by_nozzle {
                        value = laid_out(&value, &theirs, &ours);
                    }
                    Value::Many(spread(&value, list.len()))
                }
                // One value for several filaments is no one's of them.
                (Value::One(_), Value::Many(_)) if kind == Kind::Filament && filaments > 1 => {
                    continue;
                }
                (Value::One(_), preset) => Value::One(entries(preset).join(",")),
            };
            if alike(key, held, &value) {
                continue;
            }
            // A preset has its G-code with escapes, a project the text itself.
            let value = match value {
                Value::One(text) if key.ends_with("gcode") => Value::One(unescaped(&text)),
                Value::Many(texts) if key.ends_with("gcode") => {
                    Value::Many(texts.iter().map(|text| unescaped(text)).collect())
                }
                value => value,
            };
            settings.insert(key, value);
            if !NOT_SAID.contains(&key) {
                keys.push(key.to_owned());
            }
        }
        if !keys.is_empty() {
            keys.sort();
            replaced.push(Replaced {
                kind,
                filament: (kind == Kind::Filament).then_some(at),
                preset,
                keys,
            });
        }
    }
    (settings, replaced)
}

/// The vendors' preset a preset is or inherits, with its name
/// (`PresetCollection::get_selected_preset_parent`).
pub fn vendors_own(
    name: &str,
    preset: &Settings,
    kind: Kind,
    profiles: &Path,
) -> Option<(String, Settings)> {
    let parent = preset.text("inherits").unwrap_or_default().trim();
    let system = preset.text("instantiation").is_some() || preset.text("from") == Some("system");
    let name = if parent.is_empty() || system {
        name
    } else {
        parent
    };
    let (_, found) = find(profiles, kind, name)?;
    Some((name.to_owned(), found))
}

/// What of a preset differs from the vendors' preset it inherits, which a
/// project names in `different_settings_to_system` beside what was set by
/// hand (PresetBundle.cpp `full_fff_config`): without it a person's own
/// preset would be put back to its parent when the project is opened.
pub fn changed_from_parent(preset: &Settings, kind: Kind, profiles: &Path) -> Vec<String> {
    let parent = preset.text("inherits").unwrap_or_default().trim();
    if parent.is_empty()
        || preset.text("instantiation").is_some()
        || preset.text("from") == Some("system")
    {
        return Vec::new();
    }
    let Some((_, parent)) = find(profiles, kind, parent) else {
        return Vec::new();
    };
    preset_options(kind)
        .filter(|key| {
            (preset.unnoted(key).zip(parent.unnoted(key))).is_some_and(|(own, was)| !same(own, was))
        })
        .map(str::to_owned)
        .collect()
}

/// What of a project's G-code is not the installed vendors'.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OwnCode {
    /// The filament and printer presets that neither are a vendor's nor
    /// inherit one.
    pub presets: Vec<String>,
    /// The G-codes changed over the presets, by the setting's name.
    pub codes: Vec<String>,
}

/// The G-code settings of a filament and a printer (PresetBundle.cpp
/// `gcodes_key_set`).
const CODES: [&str; 11] = [
    "before_layer_change_gcode",
    "change_filament_gcode",
    "filament_end_gcode",
    "filament_start_gcode",
    "layer_change_gcode",
    "machine_end_gcode",
    "machine_pause_gcode",
    "machine_start_gcode",
    "printing_by_object_gcode",
    "template_custom_gcode",
    "time_lapse_gcode",
];

/// Looks for G-code in a project that did not come with the installed
/// profiles (PresetBundle.cpp `validate_presets`). The reference leaves out
/// what was changed over the last filament and over the printer; a changed
/// start G-code is what this is about, so those are looked at too.
pub fn own_code(project: &Settings, profiles: &Path) -> OwnCode {
    let filaments = crate::regions::filaments_in(project);
    let group = |key: &str| {
        (project.texts(key))
            .filter(|group| group.len() == filaments + 2)
            .unwrap_or_default()
    };
    let (parents, changed) = (
        group("inherits_group"),
        group("different_settings_to_system"),
    );
    let mut own = OwnCode::default();
    let mut seen: Vec<(Kind, String)> = Vec::new();
    let of = |key: &str| project.unnoted(key).map_or_else(Vec::new, entries);
    let printers = of("printer_settings_id").into_iter().take(1);
    let presets = (of("filament_settings_id")
        .into_iter()
        .take(filaments)
        .enumerate())
    .map(|(at, name)| (Kind::Filament, at + 1, name))
    .chain(printers.map(|name| (Kind::Machine, filaments + 1, name)));
    for (kind, at, name) in presets {
        // A place without a filament.
        if name.trim().is_empty() || seen.contains(&(kind, name.clone())) {
            continue;
        }
        let parent = parents.get(at).filter(|parent| !parent.is_empty());
        if find(profiles, kind, &name).is_none()
            && parent.is_none_or(|parent| find(profiles, kind, parent).is_none())
            && !own.presets.contains(&name)
        {
            own.presets.push(name.clone());
        }
        seen.push((kind, name));
    }
    for keys in changed.iter().skip(1) {
        for key in keys.split(';').map(|key| key.trim().trim_matches('"')) {
            if CODES.contains(&key) && !own.codes.iter().any(|code| code == key) {
                own.codes.push(key.to_owned());
            }
        }
    }
    own.presets.sort();
    own.codes.sort();
    own
}

/// The version of the profiles behind each vendor's presets among
/// `chosen`, as a project names them (`profile_vendor_versions`,
/// PresetBundle.cpp `project_vendor_versions`): one opened again with the
/// same profiles keeps its values.
pub fn vendor_versions(chosen: &crate::Chosen, profiles: &Path) -> Vec<String> {
    let presets = (chosen.process.iter().map(|preset| (Kind::Process, preset)))
        .chain(
            chosen
                .filaments
                .iter()
                .map(|preset| (Kind::Filament, preset)),
        )
        .chain(chosen.machine.iter().map(|preset| (Kind::Machine, preset)));
    let mut versions: Vec<String> = presets
        .filter_map(|(kind, (name, preset))| {
            let parent = preset.text("inherits").map(str::trim).unwrap_or_default();
            let (vendor, _) = find(profiles, kind, name)
                .or_else(|| (!parent.is_empty()).then(|| find(profiles, kind, parent))?)?;
            Some(format!("{}={}", vendor.name(), vendor.preset_version()))
        })
        .collect();
    versions.sort();
    versions.dedup();
    versions
}

impl crate::Model {
    /// Whether the project asks for a pause that made up a layer's least
    /// time, on the whole print, an object, a part or a height range
    /// (`min_layer_time_pause`, Config.cpp `set_deserialize_nothrow`). It
    /// was taken out with 2.4.9.15 and does nothing any more; short layers
    /// wait with consistent layer time instead.
    pub fn asks_for_the_removed_pause(&self) -> bool {
        const KEY: &str = "min_layer_time_pause";
        let asked = |text: &str| text.trim().parse::<f64>().is_ok_and(|time| time > 0.0);
        let among =
            |own: &[(String, String)]| (own.iter()).any(|(key, value)| key == KEY && asked(value));
        (self.settings()).is_some_and(|own| own.text(KEY).is_some_and(asked))
            || self.objects().iter().any(|object| {
                among(&object.settings())
                    || (object.layer_ranges().iter()).any(|range| among(&range.settings))
                    || (object.shape().parts().iter()).any(|part| {
                        part.kept
                            .as_deref()
                            .is_some_and(|kept| among(&kept.settings()))
                    })
            })
    }

    /// Puts the settings of a project just opened to the installed
    /// presets' where it does not say that they were changed; what was.
    pub fn catch_up(&mut self, profiles: &Path) -> Vec<Replaced> {
        let Some((settings, replaced)) = self.settings().map(|own| caught_up(own, profiles)) else {
            return Vec::new();
        };
        self.set_underlying(settings);
        replaced
    }

    /// Takes back what [`Model::catch_up`] put to the presets' values from
    /// `was`, the settings as they were opened, and says it was changed, so
    /// that it is saved so ("Keep project values"). False, and nothing
    /// done, where the filaments are not the same ones any more.
    pub fn keep_values(&mut self, was: &Settings, replaced: &[Replaced]) -> bool {
        let filaments = crate::regions::filaments_in(was);
        let Some(mut settings) = (self.settings())
            .filter(|now| crate::regions::filaments_in(now) == filaments)
            .map(|now| (**now).clone())
        else {
            return false;
        };
        let mut changed = (settings.texts("different_settings_to_system"))
            .map(<[String]>::to_vec)
            .unwrap_or_default();
        changed.resize(filaments + 2, String::new());
        for part in replaced {
            let at = match part.kind {
                Kind::Process => 0,
                Kind::Filament => part.filament.unwrap_or(1),
                _ => filaments + 1,
            };
            let mut keys: Vec<&str> = (changed[at].split(';'))
                .filter(|key| !key.is_empty())
                .chain(part.keys.iter().map(String::as_str))
                .collect();
            keys.sort_unstable();
            keys.dedup();
            changed[at] = keys.join(";");
            for key in &part.keys {
                if let Some(value) = was.unnoted(key) {
                    settings.insert(key.clone(), value.clone());
                }
            }
        }
        settings.insert("different_settings_to_system", Value::Many(changed));
        self.set_underlying(settings);
        true
    }
}

#[cfg(test)]
mod tests;
