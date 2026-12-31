//! Nozzles of different sizes on a printer of several extruders (an H2D
//! with a 0.4 and a 0.6 nozzle, a Snapmaker U1 with a 0.6 among its four):
//! each nozzle prints with a process made for its own size, as the
//! reference's per-nozzle processes do (NozzleProcess.cpp, PresetBundle.cpp
//! `auto_nozzle_process_in`, Snapmaker_Orca.cpp l.4040-4171).
//!
//! On a toolchanger (the U1) a filament prints from the tool of its own
//! number, or the one it was put on (`filament_nozzle_assignment`), so
//! nothing waits for a grouping there; its process has a value for each
//! flow and none for each extruder, and is given slots for both as the
//! reference's is ([`fill`]).
//!
//! What the reference does, and this module with it:
//!
//! - The plate's process "claims" a nozzle size: the one size every
//!   printer in its `compatible_printers` is for (`printer_variant`,
//!   Preset.cpp `filament_preset_nozzle_diameter`). A nozzle of another
//!   size takes the process named for it (`nozzle_process_presets`), or
//!   else the system process of its size picked for it
//!   (`pick_nozzle_process`): of the plate's vendor, made for a printer of
//!   the same model, of the plate's quality ("Standard"), of the nearest
//!   layer height.
//! - From that process the nozzle takes its speeds, accelerations and jerk
//!   (Bambu's per-extruder slots, `print_extruder_id`), its line widths
//!   (per filament: `nozzle_*_line_width`) and every other region setting
//!   (`nozzle_region_values`: walls, infill, top and bottom shells,
//!   ironing...). Everything else (supports, tower, seams) stays the
//!   plate's.
//! - The layer height of a process named for a larger nozzle says how many
//!   of the plate's layers that nozzle lays at a time
//!   (`nozzle_process_band_size`, [`layings`]).
//! - [`fill`] works all of that out into the settings, as the reference's
//!   command line fills its config before slicing; [`filament_overrides`]
//!   reads it back as what each filament's regions print with.
//!
//! A filament takes the process of the nozzle `filament_map` puts it on, as
//! in the reference with a map set by hand since aceRage/EdgeSlicer#1167.
//! An automatic map the reference makes before the walls are laid, from the
//! model (FilamentMapDecision.cpp `decide_filament_map`, #1684), by layer and
//! by object.
//!
//! Here, on an automatic map, the plate is sliced twice for it:
//! first with the plate's process for every nozzle ([`unsettle`]), which
//! shares the filaments out, and then with each filament on its nozzle as
//! if by hand (`crate::slice`), so that no nozzle prints with the other's
//! process. With a rack the pins to its nozzles limit that sharing out, by
//! the sizes the nozzles really have ([`true_sizes`]); where the pins leave
//! nothing to it (`settled_by_pins`) once is enough.
//!
//! Refused here (an error, no G-code):
//! a nozzle no process is made for, and without the vendor profiles
//! to pick from. A size set in the project (`nozzle_diameter_override`) is
//! the printer's by the time this looks (`crate::nozzle_set`).
//! [`merging`] says where the reference would
//! print the larger nozzle's layers merged into slabs (AdaptiveLayerMerge.cpp).
//!
//! What the project changes of single settings of a nozzle's process
//! (`nozzle_process_edits`, `crate::nozzle_edits`) lies over that process,
//! or over the plate's where the nozzle prints with it ([`of_nozzle`]).
//! Line widths set for one nozzle or size (`process_nozzle_line_widths`,
//! `crate::nozzle_values`) go before those of the process they stand in.
//! All that, and a process named for a nozzle, is followed on a printer whose
//! nozzles are all of one size too; with a rack only on a map set by hand:
//! said otherwise, and every nozzle prints with the plate's process then.
//!
//! The first layer of a plate where only the larger nozzle prints on the
//! bed is sized for that nozzle ([`first_layer`]).
//!
//! The prime tower (edge-tower `type1`): each filament purges and rams at
//! its own nozzle's width over a structure of the finest (WipeTower.cpp
//! `tool_line_width`), with the tower's nozzle of each filament by the map
//! too, where the reference's goes by the filament's number as above
//! (measured on h2_mix_21, map 2,1: the reference purges filament 1, on the
//! 0.6 nozzle, 0.5 mm wide and filament 2, on the 0.4, 0.75 mm wide). One
//! tower layer per print layer, as the reference's on an H2D: its ladders
//! of merged slabs per nozzle (`set_multi_diameter_print`,
//! `merged_fill_active`) run only where rack hotends count as extruders
//! (Print.cpp `_make_wipe_tower`, the H3C), which is refused.

use std::{
    collections::{BTreeMap, HashMap},
    path::Path,
};

pub(crate) use edge_config::variants::PER_NOZZLE_PROCESS_KEYS as PER_NOZZLE_KEYS;
use edge_config::{Kind, Settings, Value, Vendor};

use crate::{Failure, Names, nozzle_edits::NozzleEdits};

/// The reference's `EPSILON`.
const EPSILON: f64 = 1e-4;

fn per_nozzle_keys() -> impl Iterator<Item = &'static str> {
    PER_NOZZLE_KEYS.iter().copied()
}

/// NozzleProcess.cpp `nozzle_width_option_keys`.
const WIDTH_KEYS: [&str; 11] = [
    "line_width",
    "initial_layer_line_width",
    "outer_wall_line_width",
    "inner_wall_line_width",
    "top_surface_line_width",
    "sparse_infill_line_width",
    "internal_solid_infill_line_width",
    "support_line_width",
    "bridge_line_width",
    "skin_infill_line_width",
    "skeleton_infill_line_width",
];

/// NozzleProcess.cpp `nozzle_line_width_keys`, then the first layer's and
/// the general width (`fill_nozzle_line_widths`): each per-filament list
/// and the width it stands for.
pub(crate) const WIDTH_ARRAYS: [(&str, &str); 11] = [
    ("nozzle_outer_wall_line_width", "outer_wall_line_width"),
    ("nozzle_inner_wall_line_width", "inner_wall_line_width"),
    (
        "nozzle_sparse_infill_line_width",
        "sparse_infill_line_width",
    ),
    (
        "nozzle_internal_solid_infill_line_width",
        "internal_solid_infill_line_width",
    ),
    ("nozzle_top_surface_line_width", "top_surface_line_width"),
    ("nozzle_skin_infill_line_width", "skin_infill_line_width"),
    (
        "nozzle_skeleton_infill_line_width",
        "skeleton_infill_line_width",
    ),
    ("nozzle_bridge_line_width", "bridge_line_width"),
    ("nozzle_support_line_width", "support_line_width"),
    (
        "nozzle_initial_layer_line_width",
        "initial_layer_line_width",
    ),
    ("nozzle_line_width", "line_width"),
];

/// For each filament the layer height of the process chosen for its nozzle,
/// where it is not the plate's; else 0 (NozzleProcess.cpp
/// `fill_nozzle_layer_heights`).
const OWN_LAYER_HEIGHT: &str = "nozzle_layer_height";

/// Whether [`fill`] writes a setting with an entry for each filament.
pub(crate) fn is_per_filament(key: &str) -> bool {
    WIDTH_ARRAYS.iter().any(|(array, _)| *array == key)
        || matches!(
            key,
            "nozzle_region_values" | "nozzle_filament_process_slot" | OWN_LAYER_HEIGHT
        )
}

/// Region settings that are not process settings (`Preset::print_options`),
/// which a nozzle's process does not carry.
const NOT_PROCESS: [&str; 8] = [
    "filament_ironing_flow",
    "filament_ironing_inset",
    "filament_ironing_spacing",
    "filament_ironing_speed",
    "fuzzy_skin_skip_overhangs",
    "ironing_direction",
    "override_paint",
    "wall_infill_order",
];

/// NozzleProcess.cpp `is_process_meta_key`.
const META: [&str; 14] = [
    "inherits",
    "compatible_printers",
    "compatible_printers_condition",
    "print_settings_id",
    "print_extruder_id",
    "print_extruder_variant",
    "print_extruder_nozzle_diameter",
    "process_extruder_values",
    "process_flow_support",
    "version",
    "setting_id",
    "from",
    "name",
    "print_compatible_printers",
];

/// NozzleProcess.cpp `nozzle_region_option_keys`: the region settings a
/// nozzle's process gives besides its speeds and widths.
pub(crate) fn region_keys() -> impl Iterator<Item = &'static str> {
    crate::regions::REGION_KEYS.iter().copied().filter(|key| {
        !NOT_PROCESS.contains(key)
            && !crate::features::KEYS.contains(key)
            && !key.starts_with("nozzle_")
            && !PER_NOZZLE_KEYS.contains(key)
            && !WIDTH_KEYS.contains(key)
            && !META.contains(key)
    })
}

/// NozzleProcess.cpp `is_per_tool_process_option`.
pub(crate) fn per_tool(key: &str) -> bool {
    PER_NOZZLE_KEYS.contains(&key)
        || WIDTH_KEYS.contains(&key)
        || key == "line_width_nozzle_diameter"
        || key == "process_nozzle_line_widths"
        || region_keys().any(|region| region == key)
}

/// A value as one text, a list's entries joined by commas (as a region's
/// own settings hold it, `crate::regions::Regions::key`).
fn joined(value: &Value) -> String {
    match value {
        Value::One(text) => text.clone(),
        Value::Many(items) => items.join(","),
    }
}

/// Whether two values are the same: entry by entry, as text or as numbers.
pub(crate) fn same(a: &Value, b: &Value) -> bool {
    let entries = |value: &Value| -> Vec<String> {
        match value {
            Value::One(text) => vec![text.clone()],
            Value::Many(items) => items.clone(),
        }
    };
    let (a, b) = (entries(a), entries(b));
    a.len() == b.len() && a.iter().zip(&b).all(|(a, b)| same_text(a, b))
}

pub(crate) fn same_text(a: &str, b: &str) -> bool {
    let (a, b) = (a.trim(), b.trim());
    if a == b {
        return true;
    }
    let number = |text: &str| -> Option<(f64, bool)> {
        match text.strip_suffix('%') {
            Some(percent) => percent.trim().parse().ok().map(|v| (v, true)),
            None => text.parse().ok().map(|v| (v, false)),
        }
    };
    matches!((number(a), number(b)), (Some(x), Some(y)) if x == y)
}

/// A nozzle diameter as the reference names it in messages ("0.6").
pub(crate) fn size_text(diameter: f64) -> String {
    let text = format!("{diameter:.2}");
    let text = text.trim_end_matches('0');
    text.trim_end_matches('.').to_owned()
}

/// The diameters of the nozzles, when the printer is one this is done for:
/// two extruders or more, not one nozzle fed by many filaments
/// (NozzleProcess.cpp `has_several_process_extruders`), or one extruder
/// with a rack some filament prints from with another size than the
/// extruder's (the H3C, the P3C; `single_extruder_nozzle_rack`).
fn extruder_sizes(settings: &Settings) -> Result<Option<Vec<f64>>, Failure> {
    let diameters: Vec<f64> = (settings.floats("nozzle_diameter")?.unwrap_or_default())
        .into_iter()
        .map(|diameter| diameter.unwrap_or(0.0))
        .collect();
    let fits = match diameters.len() {
        0 => false,
        1 => crate::rack::of_another_size(settings),
        _ => settings.flag("single_extruder_multi_material")? != Some(true),
    };
    Ok(fits.then_some(diameters))
}

/// What prints with which size: the extruders' nozzles and, on a nozzle
/// rack holding other sizes (the H2C, `crate::rack`), each other size of
/// its rack some filament prints with (NozzleProcess.cpp P9's size tools,
/// "T2:0.6").
#[derive(Clone, Debug)]
pub(crate) struct Tools {
    /// Each extruder's nozzle size (`nozzle_diameter`).
    pub extruder_sizes: Vec<f64>,
    /// Each filament's extruder, from 0 ([`extruders_of`]).
    pub extruders: Vec<usize>,
    /// The size each filament prints with (`rack::filament_size`).
    pub sizes: Vec<f64>,
    /// The rack sizes some filament prints with other than its extruder's:
    /// extruder and size, in rack order.
    pub size_tools: Vec<(usize, f64)>,
    /// For each filament, its size tool, if any.
    pub tool_of: Vec<Option<usize>>,
    /// Whether the nozzles are all of the printer preset's one size, and
    /// only what the project gives them of their own tells them apart: a
    /// nozzle without that prints with the plate's process, whatever size
    /// it is made for.
    pub one_size: bool,
}

impl Tools {
    /// The size `filament` (from 1) prints with; the first extruder's for a
    /// number that is no filament.
    pub(crate) fn size_of(&self, filament: usize) -> f64 {
        (self.sizes.get(filament.wrapping_sub(1)).copied()).unwrap_or(self.extruder_sizes[0])
    }

    /// "T2" or "T2:0.6" (`nozzle_tool_id`, `nozzle_size_group_id`).
    fn id(&self, tool: usize) -> String {
        match tool.checked_sub(self.extruder_sizes.len()) {
            None => format!("T{}", tool + 1),
            Some(size) => {
                let (extruder, diameter) = self.size_tools[size];
                rack_size_id(extruder, diameter)
            }
        }
    }

    /// The tool (an extruder, then the size tools) each filament prints with.
    fn filament_tools(&self) -> Vec<usize> {
        (self.extruders.iter().zip(&self.tool_of))
            .map(|(extruder, tool)| tool.map_or(*extruder, |t| self.extruder_sizes.len() + t))
            .collect()
    }

    fn all_sizes(&self) -> Vec<f64> {
        let mut all: Vec<f64> = Vec::new();
        for size in self
            .extruder_sizes
            .iter()
            .chain(self.size_tools.iter().map(|(_, d)| d))
        {
            if !all.iter().any(|own| (own - size).abs() < 0.001) {
                all.push(*size);
            }
        }
        all
    }
}

/// The tools, where a filament prints with another size than another's
/// (two extruders of different sizes, or a filament pinned to a rack size
/// other than its extruder's), or the project has set them all to another
/// size than the printer preset's, or the plate's process is made for
/// another ([`mark_other_size`]), or it gives some nozzle a process or
/// changes of its own ([`own_processes`]); none of any other printer.
pub(crate) fn mixed(settings: &Settings) -> Result<Option<Tools>, Failure> {
    let Some(extruder_sizes) = extruder_sizes(settings)? else {
        return Ok(None);
    };
    let extruders = extruders_of(settings, extruder_sizes.len());
    let racks = crate::rack::racks(settings);
    let sizes: Vec<f64> = (0..extruders.len())
        .map(|filament| crate::rack::filament_size(settings, &racks, filament))
        .collect();
    let mut size_tools: Vec<(usize, f64)> = Vec::new();
    for (extruder, rack) in racks.iter().enumerate() {
        for nozzle in rack {
            let used = (extruders.iter().zip(&sizes)).any(|(e, size)| {
                *e == extruder
                    && crate::rack::same(*size, nozzle.diameter)
                    && !crate::rack::same(*size, extruder_sizes[extruder])
            });
            if used
                && !(size_tools.iter())
                    .any(|(e, d)| *e == extruder && crate::rack::same(*d, nozzle.diameter))
            {
                size_tools.push((extruder, nozzle.diameter));
            }
        }
    }
    let tool_of: Vec<Option<usize>> = (extruders.iter().zip(&sizes))
        .map(|(extruder, size)| {
            (size_tools.iter()).position(|(e, d)| e == extruder && crate::rack::same(*d, *size))
        })
        .collect();
    let one_size = (extruder_sizes.iter()).all(|size| (size - extruder_sizes[0]).abs() <= 1e-6);
    // All of one size the printer preset is not made for: a process of that
    // size for each (`crate::nozzle_set` leaves no other override). The
    // same where the plate's process is made for another size.
    let set = (settings
        .floats("nozzle_diameter_override")?
        .unwrap_or_default())
    .iter()
    .any(|size| size.is_some_and(|size| size > 0.0))
        || settings.get(OTHER_SIZE).is_some();
    let one_size = one_size && size_tools.is_empty() && !set;
    if one_size && !(own_processes(settings, extruder_sizes.len()) && placed(settings)) {
        return Ok(None);
    }
    Ok(Some(Tools {
        extruder_sizes,
        extruders,
        sizes,
        size_tools,
        tool_of,
        one_size,
    }))
}

/// Says that the plate's process is made for another nozzle size than the
/// printer's nozzles, all alike, have ([`mark_other_size`]).
const OTHER_SIZE: &str = "plate_process_of_another_size";

/// Looks whether the plate's process is made for the size of the printer's
/// nozzles, where those are all alike, and says so in the settings when it
/// is not: each nozzle then prints with the vendor's process of its own
/// size, as the reference picks one for every tool the plate's is not made
/// for (Snapmaker_Orca.cpp l.4155-4170 `resolve_tool`). Only a project
/// whose printer was given other nozzles by hand after its process was
/// chosen comes here: a printer preset's processes are of its size.
fn mark_other_size(settings: &mut Settings, profiles: Option<&Path>) -> Result<(), Failure> {
    settings.remove(OTHER_SIZE);
    let (Some(profiles), Some(sizes)) = (profiles, extruder_sizes(settings)?) else {
        return Ok(());
    };
    let one_size = (sizes.iter()).all(|size| (size - sizes[0]).abs() <= 1e-6);
    if one_size && !PlateProcess::of(settings, profiles)?.fits(sizes[0]) {
        settings.insert(OTHER_SIZE, Value::One("1".into()));
    }
    Ok(())
}

/// What to say where the profiles that tell a process's size are not at
/// hand ([`mark_other_size`]) and the printer's nozzles, all alike, are of
/// another size than the printer preset the project was made with.
fn of_unknown_size(settings: &Settings) -> Result<Option<String>, Failure> {
    let Some(sizes) = extruder_sizes(settings)? else {
        return Ok(None);
    };
    let preset: Option<f64> =
        (settings.text("printer_variant")).and_then(|variant| variant.parse().ok());
    let one_size = (sizes.iter()).all(|size| (size - sizes[0]).abs() <= 1e-6);
    Ok(preset
        .filter(|preset| one_size && (preset - sizes[0]).abs() > EPSILON)
        .map(|preset| {
            format!(
                "nozzle_diameter: the nozzles are {} mm and the printer preset is for {} mm; \
                 without the vendor's profiles (--profiles) the process prints as it is, where \
                 the reference takes the vendor's process for that size",
                size_text(sizes[0]),
                size_text(preset)
            )
        }))
}

/// Whether the project names a process for one of the printer's `nozzles`
/// or changes one's (`nozzle_process_presets`, `nozzle_process_edits`), or
/// widths or a filament's values go by the nozzle that prints
/// (`process_nozzle_line_widths`, `filament_nozzle_variants`).
fn own_processes(settings: &Settings, nozzles: usize) -> bool {
    (settings.texts("nozzle_process_presets").unwrap_or_default())
        .iter()
        .take(nozzles)
        .any(|name| !name.trim().is_empty())
        || NozzleEdits::of(settings).on_a_nozzle(nozzles)
        || (nozzles > 0 && width_table(settings).is_some())
        || (extruder_sizes(settings).ok().flatten())
            .is_some_and(|sizes| crate::nozzle_values::go_by_the_nozzle(settings, &sizes))
}

/// The widths set for single nozzles (`process_nozzle_line_widths`), if any.
fn width_table(process: &Settings) -> Option<&str> {
    (process.text("process_nozzle_line_widths")).filter(|table| !table.trim().is_empty())
}

/// Says that the settings are only there to share the filaments out over the
/// nozzles ([`unsettle`]).
const UNSETTLED: &str = "filament_nozzles_unsettled";

/// The sizes the extruders of a printer with a rack have, while the settings
/// are only there to share the filaments out ([`unsettle`]): the pins to its
/// nozzles go by them.
const TRUE_SIZES: &str = "filament_nozzles_true_sizes";

/// Whether an automatic map can be worked out before the nozzles' processes
/// are known: on two extruders (PrintConfig.cpp `automatic_map_before_cut`).
fn shared_out_first(extruders: usize) -> bool {
    extruders == 2
}

/// Puts the extruders' own sizes back in settings that are only there to
/// share the filaments out over a rack's nozzles, for the grouping, which
/// goes by the pins; whether they are such settings.
pub(crate) fn true_sizes(settings: &mut Settings) -> bool {
    let Some(sizes) = settings.remove(TRUE_SIZES) else {
        return false;
    };
    settings.insert("nozzle_diameter", sizes);
    true
}

/// Makes the settings those of the plate's process for every nozzle, all of
/// the size it is made for, to share the filaments out over the nozzles with:
/// that goes by which filaments a layer prints, what they flush and where
/// they lie, and by nothing a nozzle's process says. The job is then made
/// again with the filaments on their nozzles ([`take_unsettled`]).
fn unsettle(settings: &mut Settings, nozzles: usize) {
    let sizes: Vec<f64> = (settings.floats("nozzle_diameter").ok().flatten())
        .unwrap_or_default()
        .into_iter()
        .flatten()
        .collect();
    let size = size_text(reference_diameter(settings, &sizes));
    if !crate::rack::racks(settings).iter().all(Vec::is_empty)
        && let Some(own) = settings.get("nozzle_diameter").cloned()
    {
        settings.insert(TRUE_SIZES, own);
    }
    settings.insert("nozzle_diameter", Value::Many(vec![size; nozzles]));
    for key in [
        "nozzle_process_presets",
        "nozzle_process_edits",
        "nozzle_diameter_override",
        "process_nozzle_line_widths",
        "filament_nozzle_variants",
        OTHER_SIZE,
    ] {
        settings.remove(key);
    }
    settings.insert(UNSETTLED, Value::One("1".into()));
}

/// Whether the settings are only there to share the filaments out
/// ([`unsettle`]); they no longer say so after.
pub(crate) fn take_unsettled(settings: &mut Settings) -> bool {
    settings.remove(UNSETTLED).is_some()
}

/// Whether each filament's nozzle is known before the walls are laid: on a
/// toolchanger, or with the filaments mapped by hand.
fn placed(settings: &Settings) -> bool {
    let mode = settings
        .text("filament_map_mode")
        .unwrap_or("Auto For Flush");
    !crate::pipeline::groups_onto_nozzles(settings) || crate::rack::hand_set(mode)
}

/// Whether an automatic filament map leaves nothing [`fill`] lays out to
/// the grouping (rule P, `crate::rack::settle_automatic`): the extruders'
/// nozzles of one size, so a filament not pinned prints the same size and
/// process on either; every filament of a rack size of its own pinned to
/// it on the one extruder that can take the pin, which the grouping keeps
/// it on; and the process's per-extruder slots alike
/// (`process_extruder_values` off, `slots_differ`), as a filament not
/// pinned reads its extruder's slot, which only the grouping settles.
fn settled_by_pins(settings: &Settings, tools: &Tools) -> Result<bool, Failure> {
    let sizes = &tools.extruder_sizes;
    if sizes.iter().any(|size| !crate::rack::same(*size, sizes[0])) {
        return Ok(false);
    }
    let racks = crate::rack::racks(settings);
    let pinned = (tools.tool_of.iter().enumerate())
        .filter(|(_, tool)| tool.is_some())
        .all(|(filament, _)| {
            crate::rack::pin_extruders(settings, &racks, filament)
                .is_some_and(|allowed| allowed == [tools.extruders[filament]])
        });
    let split = settings.flag("process_extruder_values")? == Some(true)
        || edge_config::variants::reads_by_tool(settings);
    Ok(pinned && !split && !slots_differ(settings))
}

/// Whether which nozzle a filament prints from, and so its process, is
/// only settled after the walls are laid: shared out first then
/// ([`unsettle`]).
fn waits_for_grouping(settings: &Settings, tools: &Tools) -> Result<bool, Failure> {
    let mode = settings
        .text("filament_map_mode")
        .unwrap_or("Auto For Flush");
    // The filaments of a toolchanger are on tools of their own.
    Ok(crate::pipeline::groups_onto_nozzles(settings)
        && !crate::rack::hand_set(mode)
        && !settled_by_pins(settings, tools)?)
}

/// The extruder each filament prints from, from 0: the one `filament_map`
/// puts it on (see the module's notes on the reference), or on a
/// toolchanger the tool of its own number or the one it was put on
/// (PrintConfig.cpp `nozzle_for_filament`).
pub(crate) fn extruders_of(settings: &Settings, extruders: usize) -> Vec<usize> {
    let count = settings
        .texts("filament_diameter")
        .map_or(0, <[String]>::len);
    if !crate::pipeline::groups_onto_nozzles(settings) {
        return (0..count)
            .map(|filament| edge_config::variants::process_extruder(settings, extruders, filament))
            .collect();
    }
    let map = settings.texts("filament_map").unwrap_or_default();
    (0..count)
        .map(|filament| {
            match map
                .get(filament)
                .and_then(|entry| entry.trim().parse::<usize>().ok())
            {
                Some(extruder) if (1..=extruders).contains(&extruder) => extruder - 1,
                // Not mapped yet: the reference's best effort.
                _ if filament < extruders => filament,
                _ => 0,
            }
        })
        .collect()
}

/// A flow mode of a process slot (`FilamentVolumeType`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    Standard,
    HighFlow,
}

impl Mode {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Standard => "standard",
            Self::HighFlow => "high_flow",
        }
    }
}

/// The nozzle part of a slot's variant, "Standard" of "Direct Drive Standard".
fn nozzle_part(variant: &str) -> &str {
    ["Direct Drive ", "Bowden "]
        .iter()
        .find_map(|prefix| variant.strip_prefix(prefix))
        .filter(|rest| !rest.is_empty())
        .unwrap_or("")
}

/// PrintConfig.cpp `process_variant_flow_mode`.
pub(crate) fn flow_mode(variant: &str) -> Option<Mode> {
    match nozzle_part(variant) {
        "Standard" => Some(Mode::Standard),
        "High Flow" => Some(Mode::HighFlow),
        _ => None,
    }
}

/// PrintConfig.cpp `process_variant_fill_mode`.
pub(crate) fn fill_mode(variant: &str) -> Mode {
    if let Some(mode) = flow_mode(variant) {
        return mode;
    }
    let part = nozzle_part(variant);
    if part.contains("TPU") || !part.contains("High Flow") {
        Mode::Standard
    } else {
        Mode::HighFlow
    }
}

/// A process's per-extruder slot layout (NozzleProcess.cpp `SlotLayout`).
#[derive(Clone, Debug, Default)]
pub(crate) struct Layout {
    pub ids: Vec<usize>,
    pub variants: Vec<String>,
    pub flow_support: Vec<String>,
}

impl Layout {
    pub(crate) fn of(settings: &Settings) -> Self {
        let texts = |key: &str| {
            settings
                .texts(key)
                .map(<[String]>::to_vec)
                .unwrap_or_default()
        };
        Self {
            ids: texts("print_extruder_id")
                .iter()
                .map(|id| id.trim().parse().unwrap_or(0))
                .collect(),
            variants: texts("print_extruder_variant"),
            flow_support: texts("process_flow_support"),
        }
    }

    /// [`of`](Self::of), with the flows of a process that does not list them
    /// (Bambu's) by the names of its first two places (BambuFlowSupport.cpp
    /// `derive`).
    pub(crate) fn with_flows(settings: &Settings) -> Self {
        let mut layout = Self::of(settings);
        let of = |at: usize| (layout.variants.get(at)).and_then(|name| flow_mode(name));
        if layout.flow_support.len() < 2
            && of(0) == Some(Mode::Standard)
            && of(1) == Some(Mode::HighFlow)
        {
            layout.flow_support = [Mode::Standard, Mode::HighFlow]
                .map(|mode| mode.name().to_owned())
                .to_vec();
        }
        layout
    }

    /// The flows an extruder's nozzle has values for, Standard at least.
    fn modes(&self, extruder: usize) -> Vec<Mode> {
        let own: Vec<Option<Mode>> = if extruder < self.extruder_count() {
            (self.ids.iter().zip(&self.variants))
                .filter(|(id, _)| **id == extruder + 1)
                .map(|(_, variant)| flow_mode(variant))
                .collect()
        } else {
            let of = |name: &String| {
                [Mode::Standard, Mode::HighFlow]
                    .into_iter()
                    .find(|mode| mode.name() == name.trim())
            };
            self.flow_support.iter().map(of).collect()
        };
        let mut modes: Vec<Mode> = Vec::new();
        for mode in own.into_iter().flatten() {
            if !modes.contains(&mode) {
                modes.push(mode);
            }
        }
        if modes.is_empty() {
            modes.push(Mode::Standard);
        }
        modes
    }

    /// The extruders of a valid layout (ids 1, 1, .., 2, .., n, n >= 2), else 0.
    pub(crate) fn extruder_count(&self) -> usize {
        if self.ids.is_empty() || self.ids.len() != self.variants.len() {
            return 0;
        }
        let mut count = 0;
        for id in &self.ids {
            if *id == count + 1 {
                count += 1;
            } else if count == 0 || *id != count {
                return 0;
            }
        }
        if count >= 2 { count } else { 0 }
    }

    /// One slot for each extruder and flow the process declares, Standard
    /// where it declares none.
    pub(crate) fn for_each_extruder(&self, extruders: usize) -> (Vec<usize>, Vec<String>) {
        let variant = |mode: &String| match mode.as_str() {
            "high_flow" => "Direct Drive High Flow".to_owned(),
            _ => "Direct Drive Standard".to_owned(),
        };
        let mut modes: Vec<String> = self.flow_support.iter().map(variant).collect();
        if modes.is_empty() {
            modes.push("Direct Drive Standard".to_owned());
        }
        (1..=extruders)
            .flat_map(|id| modes.iter().map(move |mode| (id, mode.clone())))
            .unzip()
    }

    /// The column of `mode` (`process_flow_support`, Standard when it is
    /// not declared): what every extruder reads without per-extruder values.
    pub(crate) fn column(&self, size: usize, mode: Mode) -> usize {
        let index = (self.flow_support.iter())
            .position(|declared| declared == mode.name())
            .unwrap_or(0);
        if index < size { index } else { 0 }
    }

    /// The entry of a list of `size` holding extruder `extruder`'s value
    /// for `mode`.
    pub(crate) fn index(&self, size: usize, extruder: usize, mode: Mode) -> usize {
        if size == 0 {
            return 0;
        }
        if size == self.ids.len() && extruder < self.extruder_count() {
            let mut first = None;
            for (slot, id) in self.ids.iter().enumerate() {
                if *id != extruder + 1 {
                    continue;
                }
                first.get_or_insert(slot);
                if flow_mode(&self.variants[slot]) == Some(mode) {
                    return slot;
                }
            }
            if let Some(first) = first {
                return first;
            }
        }
        self.column(size, mode)
    }
}

/// The flow mode each filament prints at (`filament_volume_type`).
pub(crate) fn filament_modes(settings: &Settings, count: usize) -> Vec<Mode> {
    let kinds = settings.texts("filament_volume_type").unwrap_or_default();
    (0..count)
        .map(
            |filament| match kinds.get(filament).map(|kind| kind.trim()) {
                Some("high_flow") => Mode::HighFlow,
                _ => Mode::Standard,
            },
        )
        .collect()
}

/// `process` as nozzle `extruder` (from 0) prints with it: of each
/// per-nozzle list the nozzle's own value for each flow, as a process of
/// one nozzle has them (`process_flow_support`), and `changes` over it.
/// `plates`: it is the plate's process, of which a nozzle after the first
/// reads the first's values unless the process has them apart
/// (`process_extruder_values`, [`fill_slots`]).
///
/// **Differs** from the reference in two things, neither of them meant
/// there:
/// - its window writes a change to a speed in the place of the first
///   nozzle, whichever is shown (Tab.cpp `flow_variant_view_index`), and
///   the slice then reads the place of the nozzle itself
///   (`SlotLayout::index`), so that on an H2D a speed changed for the right
///   nozzle changes nothing. Here a change is taken from the nozzle's own
///   place, else from the first's;
/// - a nozzle that prints with the plate's process turns to its own places
///   in it with any change at all (`fill_nozzle_process_slots`), and its
///   widths are no longer scaled to its size (`fill_nozzle_line_widths`).
///   Here only what is changed changes.
fn of_nozzle(
    process: &Settings,
    extruder: usize,
    plates: bool,
    changes: Option<&Settings>,
) -> Settings {
    let layout = Layout::with_flows(process);
    let split = process.flag("process_extruder_values").ok().flatten() == Some(true);
    let modes = layout.modes(extruder);
    let mut own = process.clone();
    if let Some(changes) = changes {
        own.overlay(changes);
    }
    for key in per_nozzle_keys() {
        let list = |settings: &Settings| {
            (settings.texts(key))
                .filter(|values| !values.is_empty())
                .map(<[String]>::to_vec)
        };
        let before = list(process);
        let after = changes.and_then(list);
        let Some(size) = after.as_ref().or(before.as_ref()).map(Vec::len) else {
            continue;
        };
        let values = (modes.iter())
            .map(|mode| {
                let at = layout.index(size, extruder, *mode);
                let first = layout.column(size, *mode);
                let read = if plates && extruder > 0 && !split {
                    first
                } else {
                    at
                };
                match (&before, &after) {
                    (Some(before), Some(after)) if before.len() == size => {
                        let changed = ([at, first].into_iter())
                            .find(|place| !same_text(&after[*place], &before[*place]));
                        changed.map_or(&before[read], |place| &after[place])
                    }
                    (_, Some(after)) => &after[at],
                    (Some(before), None) => &before[read],
                    (None, None) => unreachable!("one of them has the size"),
                }
                .clone()
            })
            .collect();
        own.insert(key, Value::Many(values));
    }
    for key in [
        "print_extruder_id",
        "print_extruder_variant",
        "print_extruder_nozzle_diameter",
        "process_extruder_values",
    ] {
        own.remove(key);
    }
    own.insert(
        "process_flow_support",
        Value::Many(modes.iter().map(|mode| mode.name().to_owned()).collect()),
    );
    own
}

/// The process one nozzle prints with and what its own changes are changes
/// to: the process chosen for it, the one picked for its size, or the
/// plate's as it stands (PresetBundle.cpp `begin_nozzle_tool_view`).
#[derive(Clone, Debug)]
pub struct NozzleProcess {
    nozzle: usize,
    /// The process's name; none where it is the plate's.
    pub name: Option<String>,
    /// Where the project's lists have their places.
    raw: Settings,
    base: Settings,
}

impl NozzleProcess {
    /// Nozzle `nozzle`'s, from 0, of a printer with several; an error on any
    /// other, and where no process is made for its size. `settled` are the
    /// plate's settings ([`crate::settled`]).
    ///
    /// `own` are the person's own processes that a nozzle may be given by
    /// name ([`crate::Overrides::own_processes`]).
    pub fn of(
        settled: &Settings,
        profiles: Option<&Path>,
        own: &[(String, Settings)],
        nozzle: usize,
    ) -> Result<Self, Failure> {
        let mut settings = settled.clone();
        crate::nozzle_set::settle(&mut settings)?;
        mark_other_size(&mut settings, profiles)?;
        let sizes = extruder_sizes(&settings)?
            .filter(|sizes| nozzle < sizes.len())
            .ok_or_else(|| format!("the printer has no nozzle {} of its own", nozzle + 1))?;
        let mut name = named(&settings, nozzle);
        let mixed = mixed(&settings)?.filter(|tools| !tools.one_size);
        let mut process = None;
        if let Some(profiles) = profiles
            && (mixed.is_some() || !name.is_empty())
        {
            let mut plate = PlateProcess::of(&settings, profiles)?;
            if name.is_empty() && mixed.is_some() && !plate.fits(sizes[nozzle]) {
                name = (plate.picked(sizes[nozzle]))
                    .ok_or("no process of the printer is made for the nozzle's size")?;
            }
            if !name.is_empty() {
                process = plate.found(profiles, own, &name)?;
            }
        }
        let raw = match &process {
            // The settings the whole plate shares stay the plate's.
            Some(process) => {
                let mut own = settled.clone();
                for (key, value) in edge_config::reference_defaults().iter() {
                    if per_tool(key) {
                        own.insert(key, value.clone());
                    }
                }
                for (key, value) in process.iter() {
                    if per_tool(key) || LAYOUT.contains(&key) {
                        own.insert(key, value.clone());
                    }
                }
                own
            }
            None => settled.clone(),
        };
        Ok(Self {
            nozzle,
            base: of_nozzle(&raw, nozzle, process.is_none(), None),
            name: process.map(|_| name),
            raw,
        })
    }

    /// It without changes, one value for each flow.
    pub fn base(&self) -> &Settings {
        &self.base
    }

    /// It with a nozzle's changes, as [`NozzleEdits`] has them.
    pub fn with(&self, changes: &Settings) -> Settings {
        of_nozzle(&self.raw, self.nozzle, self.name.is_none(), Some(changes))
    }

    /// What `edited`, in the form [`base`](Self::base) has, changes, for
    /// [`NozzleEdits`]: each changed list whole, the nozzle's values in its
    /// own places, as the reference keeps it.
    pub fn changes(&self, edited: &Settings) -> Settings {
        let layout = Layout::with_flows(&self.raw);
        let modes = layout.modes(self.nozzle);
        let mut own = crate::nozzle_edits::nozzle_difference(edited, &self.base);
        for key in per_nozzle_keys() {
            let Some(values) = own.texts(key).map(<[String]>::to_vec) else {
                continue;
            };
            let mut whole = (self.raw.texts(key).unwrap_or_default()).to_vec();
            let places = match layout.extruder_count() {
                0 => layout.flow_support.len().max(1),
                _ => layout.ids.len(),
            };
            if whole.len() != places {
                let first = whole
                    .first()
                    .or(values.first())
                    .cloned()
                    .unwrap_or_default();
                whole = vec![first; places];
            }
            for (mode, value) in modes.iter().zip(values) {
                let at = layout.index(places, self.nozzle, *mode);
                whole[at] = value;
            }
            own.insert(key, Value::Many(whole));
        }
        own
    }
}

/// The settings that say how a process lays out its per-nozzle lists.
const LAYOUT: [&str; 5] = [
    "print_extruder_id",
    "print_extruder_variant",
    "print_extruder_nozzle_diameter",
    "process_extruder_values",
    "process_flow_support",
];

/// The process the project names for an extruder's nozzle, "" for none.
fn named(settings: &Settings, extruder: usize) -> String {
    (settings.texts("nozzle_process_presets"))
        .and_then(|names| names.get(extruder))
        .map(|name| name.trim().to_owned())
        .unwrap_or_default()
}

/// One vendor's presets, each read once.
struct Bundle {
    vendor: Vendor,
    machines: HashMap<String, Option<Settings>>,
}

impl Bundle {
    fn machine(&mut self, name: &str) -> Option<&Settings> {
        let vendor = &self.vendor;
        self.machines
            .entry(name.to_owned())
            .or_insert_with(|| vendor.resolve(Kind::Machine, name).ok())
            .as_ref()
    }

    /// Preset.cpp `filament_preset_nozzle_diameter`: the one nozzle size
    /// every printer in a preset's `compatible_printers` is for, 0 where
    /// they span sizes or none says one.
    fn claim(&mut self, preset: &Settings) -> f64 {
        self.size_of(preset.texts("compatible_printers").unwrap_or_default())
    }

    /// The one nozzle size all of `printers` are for, else 0.
    fn size_of(&mut self, printers: &[String]) -> f64 {
        let mut found = 0.0;
        for printer in printers {
            let Some(variant) = self
                .machine(printer)
                .and_then(|machine| machine.text("printer_variant"))
            else {
                continue;
            };
            let Ok(size) = variant.parse::<f64>() else {
                continue;
            };
            if size <= 0.0 {
                continue;
            }
            if found == 0.0 {
                found = size;
            } else if (found - size).abs() > EPSILON {
                return 0.0;
            }
        }
        found
    }

    /// The process the printer preset of `model` with every nozzle of one
    /// size names as its usual one (PresetBundle.cpp
    /// `nozzle_size_default_process`, `system_printer_variant_of_size`).
    fn usual_of_size(&mut self, model: &str, nozzles: usize, size: f64) -> Option<String> {
        let mut names: Vec<String> = (self.vendor.names(Kind::Machine))
            .map(str::to_owned)
            .collect();
        names.sort();
        names.iter().find_map(|name| {
            let preset = self.machine(name)?;
            let sizes = preset.floats("nozzle_diameter").ok().flatten()?;
            let fits = preset.text("instantiation") == Some("true")
                && preset.text("printer_model") == Some(model)
                && sizes.len() == nozzles
                && (sizes.iter()).all(|own| own.is_some_and(|own| crate::rack::same(own, size)));
            fits.then(|| preset.text("default_print_profile").map(str::to_owned))
        })?
    }

    /// Whether one of a preset's printers is of `model`.
    fn for_model(&mut self, preset: &Settings, model: &str) -> bool {
        let printers = preset
            .texts("compatible_printers")
            .map(<[String]>::to_vec)
            .unwrap_or_default();
        self.any_of_model(&printers, model)
    }

    fn any_of_model(&mut self, printers: &[String], model: &str) -> bool {
        !model.is_empty()
            && printers.iter().any(|printer| {
                self.machine(printer)
                    .and_then(|machine| machine.text("printer_model"))
                    == Some(model)
            })
    }
}

/// "Standard" of "0.20mm Standard @BBL H2D" (NozzleProcess.cpp `process_quality_word`).
fn quality_word(name: &str) -> &str {
    match (name.find("mm "), name.find(" @")) {
        (Some(mm), Some(at)) if at > mm + 3 => &name[mm + 3..at],
        _ => "",
    }
}

/// NozzleProcess.cpp `pick_nozzle_process`, over system presets.
fn pick(candidates: &[(String, f64)], plate_layer_height: f64, plate_name: &str) -> Option<String> {
    let word = quality_word(plate_name);
    candidates
        .iter()
        .min_by(|(a, a_height), (b, b_height)| {
            let rank = |name: &str, height: f64| {
                (
                    usize::from(word.is_empty() || quality_word(name) != word),
                    ((height - plate_layer_height).abs() * 1000.0).round() as i64,
                    usize::from(quality_word(name) != "Standard"),
                )
            };
            rank(a, *a_height)
                .cmp(&rank(b, *b_height))
                .then_with(|| a.cmp(b))
        })
        .map(|(name, _)| name.clone())
}

/// One of a vendor's processes.
struct Made {
    name: String,
    layer_height: f64,
    /// The one nozzle size it is made for, 0 for none in particular.
    size: f64,
    /// Whether it is made for a printer of the project's model.
    of_model: bool,
}

/// One of the person's own processes, for [`NozzleProcesses::offers`] and
/// [`plate_replacement`].
#[derive(Clone, Debug, PartialEq)]
pub struct OwnProcess {
    pub name: String,
    pub settings: Settings,
    /// The system printers it is made for: its own `compatible_printers`,
    /// else those of the process it inherits (PresetBundle.cpp
    /// `nozzle_process_binding`), one of the person's by the one it is
    /// made from.
    pub printers: Vec<String>,
    /// Whether it goes with the project's printer.
    pub fits: bool,
}

impl OwnProcess {
    fn layer_height(&self) -> f64 {
        (self.settings.float("layer_height").ok().flatten()).unwrap_or(0.0)
    }
}

/// The plate's process as the vendors know it, and what it is to a nozzle
/// of another size.
struct PlateProcess {
    /// The plate's own, whatever its process names.
    layer_height: f64,
    /// The printer's model, whose processes are picked from.
    model: String,
    /// The process its kind ("Standard") is read from: itself, or for a
    /// person's own the one it inherits (PresetBundle.cpp
    /// `auto_nozzle_process`).
    named: String,
    /// The vendor it is of, to pick other sizes' processes from.
    bundle: Option<Bundle>,
    /// The nozzle size it is made for, 0 for no particular one.
    claim: f64,
    /// The vendor's processes. Read once one is asked for.
    made: Option<Vec<Made>>,
}

impl PlateProcess {
    /// Found by its name among the vendors' system presets; a process of
    /// the person's own by the one it inherits (`inherits_group`, as the
    /// reference finds it, Snapmaker_Orca.cpp l.4150), and one that stands
    /// alone by the printers it is for (`nozzle_process_binding`).
    fn of(settings: &Settings, profiles: &Path) -> Result<Self, Failure> {
        let name = settings.text("print_settings_id").unwrap_or_default();
        let parent = (settings.texts("inherits_group"))
            .and_then(|group| group.first())
            .map_or("", String::as_str);
        let printers = ["print_compatible_printers", "compatible_printers"]
            .iter()
            .find_map(|key| settings.texts(key).filter(|printers| !printers.is_empty()))
            .unwrap_or_default();
        let mut plate = Self {
            layer_height: settings.float("layer_height")?.unwrap_or(0.0),
            model: (settings.text("printer_model").unwrap_or_default()).to_owned(),
            named: name.to_owned(),
            bundle: None,
            claim: 0.0,
            made: None,
        };
        let vendors = Vendor::list(profiles)?;
        let holding = |kind: Kind, preset: &str| -> Result<Option<Bundle>, Failure> {
            for vendor in &vendors {
                if preset.is_empty() || !lists(profiles, vendor, preset) {
                    continue;
                }
                let vendor = Vendor::open(profiles, vendor)?;
                if vendor.has(kind, preset) {
                    return Ok(Some(Bundle {
                        vendor,
                        machines: HashMap::new(),
                    }));
                }
            }
            Ok(None)
        };
        for system in [name, parent] {
            if let Some(mut bundle) = holding(Kind::Process, system)? {
                let preset = bundle.vendor.resolve(Kind::Process, system)?;
                plate.claim = bundle.claim(&preset);
                plate.bundle = Some(bundle);
                system.clone_into(&mut plate.named);
                return Ok(plate);
            }
        }
        for printer in printers {
            if let Some(mut bundle) = holding(Kind::Machine, printer)? {
                plate.claim = bundle.size_of(printers);
                plate.bundle = Some(bundle);
                return Ok(plate);
            }
        }
        // A process of no known printer: the project's printer says whose
        // processes there are to choose from.
        let printer = settings.text("printer_settings_id").unwrap_or_default();
        plate.bundle = holding(Kind::Machine, printer)?;
        Ok(plate)
    }

    /// Whether a nozzle of that size prints with it unless another is
    /// named: it is made for the size, or for no particular one.
    fn fits(&self, diameter: f64) -> bool {
        self.claim <= 0.0 || (self.claim - diameter).abs() <= EPSILON || self.bundle.is_none()
    }

    /// The vendor's processes that can be chosen.
    fn made(&mut self) -> &[Made] {
        let Some(bundle) = &mut self.bundle else {
            return &[];
        };
        self.made.get_or_insert_with(|| {
            // Every process of the vendor read side by side (a few hundred
            // files and their parents).
            let all: Vec<(String, Settings)> = {
                use rayon::prelude::*;
                let names: Vec<&str> = bundle.vendor.names(Kind::Process).collect();
                let vendor = &bundle.vendor;
                names
                    .par_iter()
                    .filter_map(|name| {
                        let preset = vendor.resolve(Kind::Process, name).ok()?;
                        Some(((*name).to_owned(), preset))
                    })
                    .collect()
            };
            (all.into_iter())
                .filter(|(_, preset)| preset.text("instantiation") == Some("true"))
                .map(|(name, preset)| Made {
                    name,
                    layer_height: preset.float("layer_height").ok().flatten().unwrap_or(0.0),
                    size: bundle.claim(&preset),
                    of_model: bundle.for_model(&preset, &self.model),
                })
                .collect()
        })
    }

    /// The system processes made for nozzles of that size on this model,
    /// each with its layer height (PresetBundle.cpp
    /// `auto_nozzle_process_in`).
    fn candidates(&mut self, diameter: f64) -> Vec<(String, f64)> {
        (self.made().iter())
            .filter(|made| {
                made.of_model && made.size > 0.0 && (made.size - diameter).abs() <= EPSILON
            })
            .map(|made| (made.name.clone(), made.layer_height))
            .collect()
    }

    /// Whether one of the person's processes can print from a nozzle of
    /// that size (PresetBundle.cpp `nozzle_process_fits_size`): made for
    /// the size on this model, or for no size in particular and for the
    /// printer.
    fn takes(&mut self, own: &OwnProcess, diameter: f64) -> bool {
        let Some(bundle) = &mut self.bundle else {
            return own.fits;
        };
        let size = bundle.size_of(&own.printers);
        let same = size > 0.0 && (size - diameter).abs() <= EPSILON;
        (same && bundle.any_of_model(&own.printers, &self.model))
            || (own.fits && (same || size <= 0.0))
    }

    /// A process by its name: a system one, the plate's vendor's first,
    /// else one of the person's `own` (Snapmaker_Orca.cpp `resolve_tool`).
    fn found(
        &self,
        profiles: &Path,
        own: &[(String, Settings)],
        name: &str,
    ) -> Result<Option<Settings>, Failure> {
        if let Some(bundle) = &self.bundle
            && bundle.vendor.has(Kind::Process, name)
        {
            return Ok(Some(bundle.vendor.resolve(Kind::Process, name)?));
        }
        for vendor in Vendor::list(profiles)? {
            if !lists(profiles, &vendor, name) {
                continue;
            }
            let vendor = Vendor::open(profiles, &vendor)?;
            if vendor.has(Kind::Process, name) {
                return Ok(Some(vendor.resolve(Kind::Process, name)?));
            }
        }
        Ok((own.iter())
            .find(|(own, _)| own == name)
            .map(|(_, preset)| preset.clone()))
    }

    /// The one picked for nozzles of that size.
    fn picked(&mut self, diameter: f64) -> Option<String> {
        let candidates = self.candidates(diameter);
        pick(&candidates, self.layer_height, &self.named)
    }
}

/// The plate's process changed for one made for the nozzle size the plate
/// goes by ([`plate_replacement`]).
#[derive(Clone, Debug, PartialEq)]
pub struct ProcessReplacement {
    pub from: String,
    pub to: String,
    /// The nozzle size the first is made for, and the one it is wanted for.
    pub made_for: f64,
    pub nozzle: f64,
}

impl std::fmt::Display for ProcessReplacement {
    /// As the reference says it (Plater.cpp
    /// `replace_incompatible_nozzle_processes`).
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Plate process \"{}\" was replaced by \"{}\": made for a {} mm nozzle, not the {} mm \
             nozzle it prints with. The project's changes to it were dropped.",
            self.from,
            self.to,
            size_text(self.made_for),
            size_text(self.nozzle)
        )
    }
}

/// The nozzle size the plate's process has to be for, where the project
/// sets sizes over the printer preset's: the finest of several, as the
/// plate's layer height is every nozzle's, or the one they all have
/// (NozzleOverride.cpp `project_plate_nozzle_size`). None where the preset's
/// are in force, where the preset itself is for several sizes, which has
/// processes of its own, and on a printer of one nozzle, whose process has
/// its widths scaled ([`crate::nozzle_set`]). `settings` hold the project's
/// sizes beside the preset's.
pub fn plate_nozzle(settings: &Settings) -> Result<Option<f64>, Failure> {
    let Some(preset) = extruder_sizes(settings)? else {
        return Ok(None);
    };
    let alike = |sizes: &[f64]| sizes.iter().all(|size| crate::rack::same(*size, sizes[0]));
    if preset[0] <= 0.0 || !alike(&preset) {
        return Ok(None);
    }
    let own = (settings.floats("nozzle_diameter_override")?).unwrap_or_default();
    let sizes: Vec<f64> = (preset.iter().enumerate())
        .map(|(at, size)| match own.get(at).copied().flatten() {
            Some(own) if own > 0.0 => own,
            _ => *size,
        })
        .collect();
    let finest = sizes.iter().copied().fold(f64::INFINITY, f64::min);
    let presets = alike(&sizes) && crate::rack::same(finest, preset[0]);
    Ok((!presets).then_some(finest))
}

/// Which process takes the place of one made for another nozzle size
/// (NozzleProcess.cpp `choose_process_replacement`): one of the same layer
/// height, the person's own before a vendor's, by name; else the usual one
/// of the printer's preset for that size; else the one nearest in layer
/// height. `own` and `vendors` are what fits the size, each with its layer
/// height.
fn choose_replacement(
    own: &[(String, f64)],
    vendors: &[(String, f64)],
    layer_height: f64,
    usual: Option<&str>,
) -> Option<String> {
    let alike = |among: &[(String, f64)]| {
        (among.iter())
            .filter(|(_, height)| (height - layer_height).abs() <= 0.0005)
            .map(|(name, _)| name.clone())
            .min()
    };
    let named = |name: &&str| own.iter().chain(vendors).any(|(own, _)| own == name);
    alike(own)
        .or_else(|| alike(vendors))
        .or_else(|| usual.filter(named).map(str::to_owned))
        .or_else(|| pick(vendors, layer_height, ""))
        .or_else(|| pick(own, layer_height, ""))
}

/// The process to print the plate with instead of the one `settings` name,
/// where that is made for another nozzle size than `nozzle`
/// ([`plate_nozzle`]): the reference's window changes it as soon as the
/// nozzles' sizes do (PresetBundle.cpp `replace_incompatible_plate_process`),
/// and its command line, which does not, refuses the layers or prints the
/// lines of the wrong nozzle. None where it fits, is made for no particular
/// size or is no vendor's, and where nothing is made for the size.
///
/// `own` are the person's processes that may be chosen too, and `hidden`
/// says which of the vendor's may not.
pub fn plate_replacement(
    settings: &Settings,
    nozzle: f64,
    profiles: &Path,
    own: &[OwnProcess],
    hidden: &dyn Fn(&str) -> bool,
) -> Result<Option<ProcessReplacement>, Failure> {
    let mut plate = PlateProcess::of(settings, profiles)?;
    if plate.fits(nozzle) {
        return Ok(None);
    }
    let mut vendors = plate.candidates(nozzle);
    vendors.retain(|(name, _)| !hidden(name));
    let height = plate.layer_height;
    let own: Vec<(String, f64)> = (own.iter())
        .filter(|own| plate.takes(own, nozzle))
        .map(|own| (own.name.clone(), own.layer_height()))
        .collect();
    let Some(bundle) = &mut plate.bundle else {
        return Ok(None);
    };
    let nozzles = settings.texts("nozzle_diameter").map_or(0, <[String]>::len);
    let usual = bundle.usual_of_size(&plate.model, nozzles, nozzle);
    let from = settings.text("print_settings_id").unwrap_or_default();
    Ok(choose_replacement(&own, &vendors, height, usual.as_deref())
        .filter(|to| to != from)
        .map(|to| ProcessReplacement {
            from: from.to_owned(),
            to,
            made_for: plate.claim,
            nozzle,
        }))
}

/// The presets a job is sliced with once the plate's process is one for its
/// nozzles ([`plate_replacement`]), and what is said of it; none where it
/// stays, and without the vendors' profiles to look in.
pub(crate) fn replaced(
    project: Option<&Settings>,
    chosen: &crate::Chosen,
    overrides: &crate::Overrides,
) -> Result<Option<(crate::Chosen, String)>, Failure> {
    let Some(profiles) = overrides.profiles.as_deref() else {
        return Ok(None);
    };
    // What the choice is read from, from the last of the project, the
    // printer, the process and what is set by hand to say it.
    let mut read = Settings::default();
    let sources = [
        project,
        chosen.machine.as_ref().map(|(_, preset)| preset),
        chosen.process.as_ref().map(|(_, preset)| preset),
        Some(&overrides.settings),
    ];
    for key in [
        "nozzle_diameter",
        "nozzle_diameter_override",
        "single_extruder_multi_material",
        "printer_model",
        "layer_height",
    ] {
        let last = (sources.iter().flatten().rev()).find_map(|settings| settings.get(key));
        if let Some(value) = last {
            read.insert(key, value.clone());
        }
    }
    let Some(nozzle) = plate_nozzle(&read)? else {
        return Ok(None);
    };
    if let Some(height) = overrides.layer_height {
        read.insert("layer_height", Value::One(format!("{height}")));
    }
    if let Some((name, process)) = &chosen.process {
        read.insert("print_settings_id", Value::One(name.clone()));
        let of = [
            (
                "inherits_group",
                process
                    .text("inherits")
                    .map(|parent| vec![parent.to_owned()]),
            ),
            (
                "print_compatible_printers",
                process.texts("compatible_printers").map(<[String]>::to_vec),
            ),
        ];
        for (key, value) in of {
            if let Some(value) = value {
                read.insert(key, Value::Many(value));
            }
        }
    } else if let Some(project) = project {
        for key in [
            "print_settings_id",
            "inherits_group",
            "print_compatible_printers",
            "compatible_printers",
        ] {
            if let Some(value) = project.get(key) {
                read.insert(key, value.clone());
            }
        }
    }
    let Some(found) = plate_replacement(&read, nozzle, profiles, &[], &|_| false)? else {
        return Ok(None);
    };
    for vendor in Vendor::list(profiles)? {
        if lists(profiles, &vendor, &found.to) {
            let vendor = Vendor::open(profiles, &vendor)?;
            if vendor.has(Kind::Process, &found.to) {
                let process = vendor.resolve(Kind::Process, &found.to)?;
                let chosen = crate::Chosen {
                    process: Some((found.to.clone(), process)),
                    ..chosen.clone()
                };
                return Ok(Some((chosen, found.to_string())));
            }
        }
    }
    Ok(None)
}

/// What decides which process each nozzle of a printer can print with,
/// read from settings before [`fill`]: equal ones have equal answers.
#[derive(Clone, Debug, PartialEq)]
pub struct NozzleProcesses {
    /// Each extruder's nozzle size.
    pub sizes: Vec<f64>,
    /// The other sizes the extruders' racks hold, each once: extruder, from
    /// 0, and size. What prints from one has that size's process.
    pub rack: Vec<(usize, f64)>,
    /// Whether the nozzles are of more than one size, or all of another
    /// than their printer's preset: a process chosen for one lays layers
    /// of its own height then, as many of the plate's as make it up. On
    /// nozzles of one size the plate's layers are everyone's.
    pub mixed: bool,
    /// Whether no nozzle prints with a process of its own unless every
    /// filament is put on a nozzle by hand, as they are shared out while
    /// the slice is made (a rack of nozzles): nozzles of two sizes are
    /// refused then, on others the plate's process is printed.
    pub by_hand_only: bool,
    /// The settings the answer is read from.
    read: Settings,
}

/// What one nozzle can print with ([`NozzleProcesses::offers`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NozzleOffer {
    /// Whether it prints with the plate's process where none is chosen: it
    /// is made for its size, or for none in particular.
    pub plates: bool,
    /// The process picked for its size, where it does not; none where the
    /// printer has none for it, which is refused.
    pub picked: Option<String>,
    /// The vendor's processes that can be named for it
    /// (`nozzle_process_presets`; PresetBundle.cpp
    /// `nozzle_process_candidates`): made for its size on the printer's
    /// model, or for the printer and no size in particular.
    pub choices: Vec<String>,
    /// The person's own that can be.
    pub own: Vec<String>,
}

impl NozzleProcesses {
    /// Of a printer with several nozzles; none of any other. `settings`
    /// have the sizes set in the project beside the printer's
    /// ([`crate::settled`]).
    pub fn of(settings: &Settings) -> Result<Option<Self>, Failure> {
        let mut settings = settings.clone();
        crate::nozzle_set::settle(&mut settings)?;
        let Some(sizes) = extruder_sizes(&settings)? else {
            return Ok(None);
        };
        let tools = mixed(&settings)?.filter(|tools| !tools.one_size);
        let waits = match &tools {
            Some(tools) => waits_for_grouping(&settings, tools)?,
            None => !placed(&settings),
        };
        let mut rack: Vec<(usize, f64)> = Vec::new();
        for (extruder, places) in crate::rack::racks(&settings).iter().enumerate() {
            for place in places {
                let known = |size: f64| crate::rack::same(size, place.diameter);
                if !sizes.get(extruder).is_none_or(|own| known(*own))
                    && !rack
                        .iter()
                        .any(|(on, size)| *on == extruder && known(*size))
                {
                    rack.push((extruder, place.diameter));
                }
            }
        }
        let mut read = Settings::default();
        for key in [
            "print_settings_id",
            "inherits_group",
            "print_compatible_printers",
            "compatible_printers",
            "layer_height",
            "printer_model",
            "printer_settings_id",
        ] {
            if let Some(value) = settings.get(key) {
                read.insert(key, value.clone());
            }
        }
        Ok(Some(Self {
            by_hand_only: waits && !shared_out_first(sizes.len()),
            mixed: tools.is_some(),
            sizes,
            rack,
            read,
        }))
    }

    /// What each nozzle can print with, and after them each of `rack`.
    /// Reads the vendor's processes.
    /// `own` are the person's own, and `offered` says which of the
    /// vendor's go with the printer chosen.
    pub fn offers(
        &self,
        profiles: &Path,
        own: &[OwnProcess],
        offered: &dyn Fn(&str) -> bool,
    ) -> Result<Vec<NozzleOffer>, Failure> {
        let mut plate = PlateProcess::of(&self.read, profiles)?;
        let nozzles = self.sizes.iter().map(|size| (size, !self.mixed));
        let rack = self.rack.iter().map(|(_, size)| (size, false));
        Ok((nozzles.chain(rack))
            .map(|(size, plates)| {
                let plates = plates || plate.fits(*size);
                let mut choices: Vec<String> = (plate.made().iter())
                    .filter(|made| {
                        let same = made.size > 0.0 && (made.size - size).abs() <= EPSILON;
                        (same && made.of_model)
                            || ((same || made.size <= 0.0) && offered(&made.name))
                    })
                    .map(|made| made.name.clone())
                    .collect();
                choices.sort();
                let mut mine: Vec<String> = (own.iter())
                    .filter(|own| plate.takes(own, *size))
                    .map(|own| own.name.clone())
                    .collect();
                mine.sort();
                NozzleOffer {
                    plates,
                    picked: (!plates).then(|| plate.picked(*size)).flatten(),
                    choices,
                    own: mine,
                }
            })
            .collect())
    }
}

/// The name of a size in an extruder's rack, from 0: "T2:0.6"
/// (NozzleProcess.cpp `nozzle_size_group_id`).
pub fn rack_size_id(extruder: usize, size: f64) -> String {
    format!("T{}:{}", extruder + 1, size_text(size))
}

/// The tool's name in messages: "Left (T1)", "Right (T2)" on Bambu's
/// two-extruder machines, "T3" on the others (NozzleProcess.cpp
/// `nozzle_tool_name`).
fn tool_name(extruder: usize, sides: bool) -> String {
    if !sides {
        return format!("T{}", extruder + 1);
    }
    format!(
        "{} (T{})",
        if extruder == 0 { "Left" } else { "Right" },
        extruder + 1
    )
}

/// A width as a list holds it: as given, or a number worked out.
fn width_text(value: f64, percent: bool) -> String {
    if percent {
        format!("{value}%")
    } else {
        format!("{value}")
    }
}

fn parse_width(text: &str) -> Option<(f64, bool)> {
    let text = text.trim();
    match text.strip_suffix('%') {
        Some(percent) => percent.trim().parse().ok().map(|v| (v, true)),
        None => text.parse().ok().map(|v| (v, false)),
    }
}

/// A 0 of these widths means "line_width"; a 0 bridge width means auto and a
/// 0 first-layer width "the role widths".
fn zero_is_line_width(key: &str) -> bool {
    !matches!(
        key,
        "bridge_line_width" | "initial_layer_line_width" | "line_width"
    )
}

/// The size a printer preset's name ends in, "Snapmaker U1 (0.4 nozzle)"
/// or a process's after it (NozzleOverride.cpp `split_printer_nozzle_name`).
fn named_size(name: &str) -> Option<f64> {
    let before = &name[..name.rfind(" nozzle")?];
    let start = (before.rfind(|c: char| !(c.is_ascii_digit() || c == '.'))).map_or(0, |at| {
        at + before[at..].chars().next().map_or(1, char::len_utf8)
    });
    (before[start..].parse().ok()).filter(|size| (0.05..3.0).contains(size))
}

/// The finest nozzle's size, where the project's sizes are not the printer
/// preset's one and the plate's process is made for the finest: its widths
/// in mm are that nozzle's. None otherwise (NozzleOverride.cpp
/// `finest_nozzle_plate_process_size`).
fn finest_nozzles_process(settings: &Settings, diameters: &[f64]) -> Option<f64> {
    let variant = settings.text("printer_variant")?;
    let mut sizes = (variant.split(|c: char| !(c.is_ascii_digit() || c == '.')))
        .filter_map(|part| part.parse::<f64>().ok());
    // A preset for several sizes (a U1 0.4+0.6) has processes of its own.
    let (preset, None) = (sizes.next()?, sizes.next()) else {
        return None;
    };
    let finest = (diameters.iter().copied().filter(|size| *size > 0.0)).reduce(f64::min)?;
    let mixed = (diameters.iter()).any(|size| *size > 0.0 && !crate::rack::same(*size, finest));
    // A printer of one nozzle keeps its preset's size.
    let several = diameters.len() > 1
        && settings
            .flag("single_extruder_multi_material")
            .ok()
            .flatten()
            != Some(true);
    if crate::rack::same(finest, preset) || !(mixed || several) {
        return None;
    }
    // The size every printer named gives, none where they disagree.
    let given = |names: &[String]| {
        let mut sizes = names.iter().filter_map(|name| named_size(name));
        let first = sizes.next()?;
        sizes
            .all(|size| crate::rack::same(size, first))
            .then_some(first)
    };
    let first = |key: &str| {
        settings
            .texts(key)?
            .get(..1)
            .filter(|name| !name[0].is_empty())
    };
    let made_for = (settings.texts("print_compatible_printers").and_then(given))
        .or_else(|| first("print_settings_id").and_then(given))
        .or_else(|| first("inherits_group").and_then(given))?;
    crate::rack::same(made_for, finest).then_some(finest)
}

/// NozzleProcess.cpp `line_width_reference_diameter`.
fn reference_diameter(settings: &Settings, diameters: &[f64]) -> f64 {
    if let Ok(Some(own)) = settings.float("line_width_nozzle_diameter")
        && own > 0.0
    {
        return own;
    }
    if let Some(finest) = finest_nozzles_process(settings, diameters) {
        return finest;
    }
    if let Some(variant) = settings.text("printer_variant")
        && let Some(start) = variant.find(|c: char| c.is_ascii_digit() || c == '.')
    {
        let rest = &variant[start..];
        let end = rest
            .find(|c: char| !(c.is_ascii_digit() || c == '.'))
            .unwrap_or(rest.len());
        if let Ok(size) = rest[..end].parse::<f64>()
            && size > 0.05
            && size < 3.0
        {
            return size;
        }
    }
    diameters.first().copied().unwrap_or(0.0)
}

/// NozzleProcess.cpp `nozzle_width_for`: the plate's width of `key` on
/// `tool` (from 1; 0 where it is not known) with a nozzle of `diameter`: the
/// one set for that nozzle by hand ([`width_table`]), else the plate's, an
/// absolute one scaled from the size the process is made for where the
/// printer's nozzles are not all of one size. Second: whether it is not
/// simply the plate's.
fn plate_width_for(
    settings: &Settings,
    key: &str,
    tool: usize,
    diameter: f64,
    diameters: &[f64],
) -> (String, bool) {
    let set = width_table(settings)
        .and_then(|table| crate::nozzle_values::width(table, key, tool, diameter));
    if let Some(set) = set {
        return (set, true);
    }
    let plate = plate_width(settings, key).to_owned();
    let Some((value, percent)) = parse_width(&plate) else {
        return (plate, false);
    };
    if value == 0.0 && zero_is_line_width(key) {
        let (line, scaled) = plate_width_for(settings, "line_width", tool, diameter, diameters);
        return if scaled { (line, true) } else { (plate, false) };
    }
    if percent || value <= 0.0 || diameter <= 0.0 {
        return (plate, false);
    }
    let reference = reference_diameter(settings, diameters);
    if reference <= 0.0 || (reference - diameter).abs() < 0.001 {
        return (plate, false);
    }
    let scaled = (value * diameter / reference * 10000.0).round() / 10000.0;
    (width_text(scaled, false), true)
}

/// The plate's width of `key` as it is given, and where it is not what the
/// reference has for it by itself: 0 for most, the nozzle's own width for
/// the bands of a locked zigzag.
fn plate_width<'a>(settings: &'a Settings, key: &str) -> &'a str {
    let first = |settings: &'a Settings| settings.texts(key)?.first().map(String::as_str);
    first(settings)
        .or_else(|| first(edge_config::reference_defaults()))
        .unwrap_or("0")
}

/// Scales the widths given in mm to nozzles that are all of `diameter`,
/// where the printer preset's are `preset`; whether any changed.
pub(crate) fn scale_widths(settings: &mut Settings, diameter: f64, preset: &[f64]) -> bool {
    let scaled: Vec<(&str, String)> = (WIDTH_KEYS.iter())
        .filter(|key| settings.get(key).is_some())
        .filter_map(|key| {
            let (width, scaled) = plate_width_for(settings, key, 1, diameter, preset);
            // A 0 goes on standing for `line_width`, which is scaled itself.
            let zero = (settings.texts(key).and_then(|texts| texts.first()))
                .and_then(|text| parse_width(text))
                .is_some_and(|(value, _)| value == 0.0);
            (scaled && !zero).then_some((*key, width))
        })
        .collect();
    for (key, width) in &scaled {
        settings.insert(*key, Value::One(width.clone()));
    }
    !scaled.is_empty()
}

/// On a printer of one nozzle the widths set for it by hand
/// ([`width_table`]) are simply the plate's.
fn set_the_one_nozzles(settings: &mut Settings) -> Result<(), Failure> {
    let sizes = settings.floats("nozzle_diameter")?.unwrap_or_default();
    let (Some(Some(size)), None) = (sizes.first(), extruder_sizes(settings)?) else {
        return Ok(());
    };
    let Some(table) = width_table(settings).map(str::to_owned) else {
        return Ok(());
    };
    for key in WIDTH_KEYS {
        if let Some(width) = crate::nozzle_values::width(&table, key, 1, *size) {
            settings.insert(key, Value::One(width));
        }
    }
    Ok(())
}

/// Whether a vendor's index names `preset` at all: read as text, so the
/// vendors that do not are not opened (opening one reads the filament
/// library's index too).
pub(crate) fn lists(profiles: &Path, vendor: &str, preset: &str) -> bool {
    std::fs::read_to_string(profiles.join(format!("{vendor}.json")))
        .is_ok_and(|index| index.contains(&format!("\"{preset}\"")))
}

/// Each nozzle's process, as far as it is a nozzle's own: its settings
/// laid over the reference's defaults, or none where the nozzle prints
/// with the plate's.
type Sources = Vec<Option<Settings>>;

/// Works out each nozzle's process and fills the settings with what each
/// nozzle and filament prints with (NozzleProcess.cpp
/// `fill_nozzle_process_slots`, `resolve_nozzle_line_widths`; the command
/// line's resolving of each tool, Snapmaker_Orca.cpp l.4040-4171). Does
/// nothing unless some filament prints with another size than another
/// ([`mixed`]). Returns notes.
///
/// The tools are the extruders ("T1", "T2") and, on a rack of mixed sizes,
/// each other size of the rack a filament is pinned to ("T2:0.6", named
/// in `nozzle_slot_process_presets` or picked for its size as an extruder's
/// is). A filament on such a size prints with its tool's process: its
/// widths and region settings per filament, its speeds from slots of its
/// own added to the extruder's (`nozzle_filament_process_slot`), as the
/// reference lays them out.
pub(crate) fn fill(
    settings: &mut Settings,
    profiles: Option<&Path>,
    persons_own: &[(String, Settings)],
) -> Result<Vec<String>, Failure> {
    // Each filament's own slot is worked out anew: a project's would point
    // into the layout it was saved with (NozzleProcess.cpp
    // `fill_nozzle_process_slots` clears it first).
    if extruder_sizes(settings)?.is_some() {
        settings.remove("nozzle_filament_process_slot");
        settings.remove(OWN_LAYER_HEIGHT);
    }
    let mut first_notes: Vec<String> = Vec::new();
    first_notes.extend(width_table(settings).and_then(|table| {
        let problems = crate::nozzle_values::width_problems(table, &WIDTH_KEYS);
        let first = problems.into_iter().next()?;
        Some(format!(
            "process_nozzle_line_widths: left out in part: {first}"
        ))
    }));
    set_the_one_nozzles(settings)?;
    mark_other_size(settings, profiles)?;
    let Some(tools) = mixed(settings)? else {
        let nozzles = extruder_sizes(settings)?.map_or(0, |sizes| sizes.len());
        let mut notes = first_notes;
        notes.extend(
            (profiles.is_none().then(|| of_unknown_size(settings)))
                .transpose()?
                .flatten(),
        );
        if own_processes(settings, nozzles) && shared_out_first(nozzles) {
            unsettle(settings, nozzles);
        } else if own_processes(settings, nozzles) {
            notes.push(format!(
                "nozzle_process_presets, nozzle_process_edits, process_nozzle_line_widths, \
                 filament_nozzle_variants: with filament_map_mode \"{}\" \
                 which nozzle each filament prints from is only settled after its walls are laid, \
                 so every nozzle prints with the plate's process; set the filaments' nozzles by \
                 hand (Manual)",
                settings
                    .text("filament_map_mode")
                    .unwrap_or("Auto For Flush")
            ));
        }
        return Ok(notes);
    };
    let all = tools.all_sizes();
    let sizes = format!(
        "nozzles of {} sizes ({} mm)",
        match all.len() {
            2 => "two".to_owned(),
            3 => "three".to_owned(),
            n => n.to_string(),
        },
        {
            let mut words: Vec<String> = all.iter().map(|size| size_text(*size)).collect();
            let last = words.pop().unwrap_or_default();
            if words.is_empty() {
                last
            } else {
                format!("{} and {last}", words.join(", "))
            }
        }
    );
    let refuse =
        |what: &str| -> Failure { format!("{sizes}: {what}; no G-code was written").into() };
    let mode = settings
        .text("filament_map_mode")
        .unwrap_or("Auto For Flush");
    // The filaments of a toolchanger are on tools of their own.
    let sides = crate::pipeline::groups_onto_nozzles(settings);
    if waits_for_grouping(settings, &tools)? {
        if shared_out_first(tools.extruder_sizes.len()) {
            unsettle(settings, tools.extruder_sizes.len());
            return Ok(Vec::new());
        }
        return Err(refuse(&format!(
            "with filament_map_mode \"{mode}\" which nozzle each filament prints from, and so \
             the process its walls and fill are laid with, is only settled after they are laid; \
             set the filaments' nozzles by hand (Manual)"
        )));
    }
    let mut plate = match profiles {
        Some(profiles) => Some((PlateProcess::of(settings, profiles)?, profiles)),
        None if tools.one_size => None,
        None => {
            return Err(refuse(
                "each nozzle prints with a process of its own size, picked from the vendor's \
                 profiles, and none were given (--profiles or EDGE_PROFILES)",
            ));
        }
    };
    // What a process with values for each nozzle size gives a rack's sizes:
    // laid out by extruder it has no place for them.
    let sized = edge_config::variants::place_sizes(settings);
    let by_size = (!tools.size_tools.is_empty() && sized.is_some()).then(|| settings.clone());
    crate::nozzle_values::by_size(settings)?;
    let mut notes = first_notes;
    let edits = NozzleEdits::of(settings);
    for (id, key) in &edits.others {
        notes.push(format!(
            "nozzle_process_edits: {key} is one setting for the whole plate; what the project \
             changes it to for {id} is left out"
        ));
    }
    let extruders = tools.extruder_sizes.len();
    for id in edits.ids() {
        let side = id.split_once(':').map_or(id, |(side, _)| side);
        if !(0..extruders).any(|nozzle| crate::nozzle_edits::nozzle_id(nozzle) == side) {
            notes.push(format!(
                "nozzle_process_edits: the changes for {id} are left out, as no filament prints \
                 from a nozzle of that name"
            ));
        }
    }
    // Each tool's process named in the project: an extruder's in
    // `nozzle_process_presets`, a rack size's in `nozzle_slot_process_presets`
    // ("T2:0.6" and the name on the next line, NozzleProcess.cpp
    // `nozzle_slot_process_names`).
    let slot_names: Vec<(String, String)> = (settings.texts("nozzle_slot_process_presets"))
        .unwrap_or_default()
        .iter()
        .filter_map(|entry| {
            let (id, name) = entry.split_once('\n')?;
            let (id, name) = (id.trim(), name.trim());
            (!id.is_empty() && !name.is_empty()).then(|| (id.to_owned(), name.to_owned()))
        })
        .collect();
    let tool_count = tools.extruder_sizes.len() + tools.size_tools.len();
    let names: Vec<String> = (0..tool_count)
        .map(|tool| {
            if tool < tools.extruder_sizes.len() {
                named(settings, tool)
            } else {
                let id = tools.id(tool);
                (slot_names.iter())
                    .find(|(own, _)| *own == id)
                    .map(|(_, name)| name.clone())
                    .unwrap_or_default()
            }
        })
        .collect();
    let defaults = edge_config::reference_defaults();
    // What a nozzle has of its own is laid out beside the plate's value,
    // which a project may leave to the default.
    let changed: Vec<&str> = (edits.ids())
        .filter_map(|id| edits.get(id))
        .flat_map(|own| own.iter().map(|(key, _)| key))
        .collect();
    if !changed.is_empty() {
        for key in changed.into_iter().chain(WIDTH_KEYS) {
            if settings.get(key).is_none()
                && let Some(value) = defaults.get(key)
            {
                settings.insert(key, value.clone());
            }
        }
    }
    let mut sources: Sources = vec![None; tool_count];
    let mut heights = vec!["0".to_owned(); tool_count];
    for tool in 0..tool_count {
        let (extruder, diameter) = match tool.checked_sub(tools.extruder_sizes.len()) {
            None => (tool, tools.extruder_sizes[tool]),
            Some(size) => tools.size_tools[size],
        };
        let id = tools.id(tool);
        let chosen = !names[tool].is_empty();
        let mut name = names[tool].clone();
        if let Some((plate, _)) = &mut plate
            && name.is_empty()
            && !tools.one_size
            && !plate.fits(diameter)
        {
            name = plate.picked(diameter).ok_or_else(|| {
                refuse(&if tool < tools.extruder_sizes.len() {
                    format!(
                        "{tool} has a {size} mm nozzle, and neither the plate's process nor any \
                         process of this printer is made for {size} mm nozzles",
                        tool = tool_name(extruder, sides),
                        size = size_text(diameter)
                    )
                } else {
                    // NozzleProcess.cpp `nozzle_size_group_missing_error`.
                    format!(
                        "{side} {size} (the rack's {size} mm nozzles): neither the plate's \
                         process nor any process of this printer is made for {size} mm nozzles; \
                         choose one for {id} in nozzle_slot_process_presets, or change the \
                         rack's nozzles",
                        side = if extruder == 0 { "Left" } else { "Right" },
                        size = size_text(diameter)
                    )
                })
            })?;
            notes.push(format!(
                "per-nozzle process: {id} ({} mm) uses '{name}', picked for its size",
                size_text(diameter)
            ));
        }
        // A named process is one of the vendors' system presets, or one of
        // the person's own.
        let base = match &plate {
            Some((plate, profiles)) if !name.is_empty() => {
                plate.found(profiles, persons_own, &name)?
            }
            _ => (persons_own.iter())
                .find(|(own, _)| *own == name)
                .map(|(_, preset)| preset.clone()),
        };
        if base.is_none() && !name.is_empty() {
            let missing = format!(
                "the process \"{name}\" named for {id} is neither a vendor's nor one of your own"
            );
            if !tools.one_size {
                return Err(refuse(&missing));
            }
            // As the reference's command line does (Snapmaker_Orca.cpp
            // l.4176).
            notes.push(format!(
                "nozzle_process_presets: {missing}; {id} prints with the plate's"
            ));
        }
        // On nozzles of one size the plate's layers are everyone's.
        if chosen
            && !tools.one_size
            && let Some(base) = &base
            && let Some(own) = base.float("layer_height")?
            && let Some(plate) = settings.float("layer_height")?
            && (own - plate).abs() > EPSILON
        {
            heights[tool] = size_text(own);
        }
        let changes = edits.get(&id);
        let mut process = defaults.clone();
        match &base {
            Some(base) => process.overlay(base),
            None if changes.is_none() => continue,
            // The plate's own, its widths for the nozzle's size.
            None => {
                process.overlay(settings);
                for key in WIDTH_KEYS {
                    let (width, scaled) = plate_width_for(
                        settings,
                        key,
                        extruder + 1,
                        diameter,
                        &tools.extruder_sizes,
                    );
                    if scaled && !same_text(plate_width(settings, key), "0") {
                        process.insert(key, Value::One(width));
                    }
                }
            }
        }
        if let Some(changes) = changes {
            process = of_nozzle(&process, extruder, base.is_none(), Some(changes));
            sources[tool] = Some(process);
            continue;
        }
        let differs = process.iter().any(|(key, value)| {
            per_tool(key) && settings.get(key).is_none_or(|plate| !same(value, plate))
        });
        if differs {
            sources[tool] = Some(process);
        }
    }
    let filament_tools = tools.filament_tools();
    if heights.iter().any(|height| height != "0") {
        let own = (filament_tools.iter()).map(|tool| heights[*tool].clone());
        settings.insert(OWN_LAYER_HEIGHT, Value::Many(own.collect()));
    }
    if sources.iter().all(Option::is_none) {
        // No nozzle has a process of its own: the plate's widths, scaled
        // for a nozzle of another size (Print::apply's
        // `resolve_nozzle_line_widths`), and only when one changes or is of
        // another nozzle's size: a width given as a share stays as it is
        // written and is a share of the filament's own nozzle (the process
        // of the U1 with 0.4 and 0.6 mm nozzles).
        let arrays = width_arrays(settings, &sources, &filament_tools, &tools);
        let changed = arrays
            .iter()
            .zip(WIDTH_ARRAYS)
            .any(|((_, values), (_, key))| {
                let plate = plate_width(settings, key);
                values.iter().any(|value| !same_text(value, plate))
            });
        let first = tools.extruder_sizes[0];
        let other_size = tools.sizes.iter().any(|size| (size - first).abs() > 1e-9);
        if changed || other_size {
            for (array, values) in arrays {
                settings.insert(array, Value::Many(values));
            }
        }
        if by_size.is_some() {
            let by_size = by_size.as_ref();
            fill_slots(settings, &sources, by_size, &filament_tools, &tools);
        }
        return Ok(notes);
    }
    // Supports in the filament at hand are no one nozzle's (NozzleProcess.cpp
    // `stamp_nozzle_line_widths`): only slabs tell the nozzles apart there.
    if tools.one_size
        && settings.flag("enable_support")? == Some(true)
        && settings.integer("support_filament")?.unwrap_or(0) == 0
    {
        const KEY: &str = "support_line_width";
        let plate = settings.text(KEY).unwrap_or("0");
        for id in edits.ids() {
            let own = edits.get(id).and_then(|own| own.text(KEY));
            if own.is_some_and(|own| !same_text(own, plate)) {
                notes.push(format!(
                    "nozzle_process_edits: {KEY} of {id} is for supports in a filament chosen \
                     for them (support_filament); supports in the filament at hand keep the \
                     plate's"
                ));
            }
        }
    }
    let by_size = by_size.as_ref();
    fill_slots(settings, &sources, by_size, &filament_tools, &tools);
    for (array, values) in width_arrays(settings, &sources, &filament_tools, &tools) {
        settings.insert(array, Value::Many(values));
    }
    let regions = region_values(settings, &sources, &filament_tools);
    settings.insert("nozzle_region_values", Value::Many(regions));
    let differ = slots_differ(settings);
    let split = settings.flag("process_extruder_values")? == Some(true);
    let own = names.iter().any(|name| !name.is_empty()) || !edits.is_empty();
    if split || differ || own {
        settings.insert(
            "process_extruder_values",
            Value::One(if split || differ { "1" } else { "0" }.to_owned()),
        );
        if settings.get("nozzle_process_presets").is_none() {
            settings.insert("nozzle_process_presets", Value::Many(Vec::new()));
        }
    }
    Ok(notes)
}

/// NozzleProcess.cpp `fill_nozzle_line_widths`: per filament, each width
/// of the process of the tool it prints with (`filament_tools`), or the
/// plate's scaled to its nozzle's size.
fn width_arrays(
    settings: &Settings,
    sources: &Sources,
    filament_tools: &[usize],
    tools: &Tools,
) -> Vec<(String, Vec<String>)> {
    WIDTH_ARRAYS
        .iter()
        .map(|(array, key)| {
            let values = (filament_tools.iter().enumerate())
                .map(|(filament, tool)| {
                    let diameter = tools.sizes[filament];
                    let number = tools.extruders[filament] + 1;
                    let Some(source) = &sources[*tool] else {
                        let sizes = &tools.extruder_sizes;
                        return plate_width_for(settings, key, number, diameter, sizes).0;
                    };
                    // The process's own table of widths goes first.
                    let own = |key: &str| {
                        width_table(source)
                            .and_then(|table| {
                                crate::nozzle_values::width(table, key, number, diameter)
                            })
                            .or_else(|| source.texts(key)?.first().cloned())
                    };
                    let plate = plate_width(settings, key).to_owned();
                    let width = own(key);
                    if !zero_is_line_width(key) {
                        return width.unwrap_or(plate);
                    }
                    let value = width.as_deref().and_then(parse_width);
                    let width = match value {
                        Some((v, _)) if v != 0.0 => width,
                        _ => own("line_width"),
                    };
                    match width.as_deref().and_then(parse_width) {
                        Some((v, _)) if v > 0.0 => width.unwrap_or(plate),
                        _ => plate,
                    }
                })
                .collect();
            ((*array).to_owned(), values)
        })
        .collect()
}

/// NozzleProcess.cpp `fill_nozzle_region_values`: the region settings some
/// tool's process sets otherwise than the plate, per filament as
/// "key = value" lines.
fn region_values(settings: &Settings, sources: &Sources, filament_tools: &[usize]) -> Vec<String> {
    let keys: Vec<&str> = region_keys()
        .filter(|key| {
            settings.get(key).is_some_and(|plate| {
                sources
                    .iter()
                    .flatten()
                    .any(|source| source.get(key).is_some_and(|own| !same(own, plate)))
            })
        })
        .collect();
    if keys.is_empty() {
        return Vec::new();
    }
    filament_tools
        .iter()
        .map(|tool| {
            keys.iter()
                .map(|key| {
                    let value = sources[*tool]
                        .as_ref()
                        .and_then(|source| source.get(key))
                        .or_else(|| settings.get(key))
                        .map(joined)
                        .unwrap_or_default();
                    format!("{key} = {value}")
                })
                .collect::<Vec<_>>()
                .join("\n")
        })
        .collect()
}

/// NozzleProcess.cpp `fill_nozzle_process_slots`, the speeds part: every
/// per-nozzle list laid out per extruder slot, a nozzle with a process of
/// its own taking that process's values. The filaments of a rack size
/// whose process is not their extruder's get slots of their own, one per
/// flow mode of the extruder, right after the extruder's
/// (`print_extruder_id` 1, 1, 1, 2, 2, 2, 2), and each such filament its
/// slot (`nozzle_filament_process_slot`; -1 for the others).
///
/// A process without extruder slots (the U1's, a value for each flow) gets
/// one for each extruder and flow it declares (`process_flow_support`):
/// 1, 1, 2, 2, 3, 3, 4, 4.
///
/// `by_size` is the plate's process as it was where it has values for each
/// nozzle size: a rack size without a process of its own prints with those
/// of its size there (`process_diameter_slot`).
fn fill_slots(
    settings: &mut Settings,
    sources: &Sources,
    by_size: Option<&Settings>,
    filament_tools: &[usize],
    tools: &Tools,
) {
    let plate = Layout::of(settings);
    let keep = plate.extruder_count() == tools.extruder_sizes.len();
    let (ids, variants) = if keep {
        (plate.ids.clone(), plate.variants.clone())
    } else {
        plate.for_each_extruder(tools.extruder_sizes.len())
    };
    let split = settings.flag("process_extruder_values").ok().flatten() == Some(true);
    let extruder_tools = tools.extruder_sizes.len();
    // Each slot: its extruder, variant, place in the plate's layout (none
    // for an added one) and the tool whose process it holds.
    struct Slot {
        extruder: usize,
        variant: String,
        orig: Option<usize>,
        tool: usize,
    }
    let mut slots: Vec<Slot> = (ids.iter().zip(&variants).enumerate())
        .map(|(orig, (id, variant))| Slot {
            extruder: id - 1,
            variant: variant.clone(),
            orig: Some(orig),
            tool: id - 1,
        })
        .collect();
    // The groups, in filament order: a size tool whose process differs
    // from its extruder's (both the plate's is no group, unless that has
    // values for each size).
    let mut groups: Vec<usize> = Vec::new();
    for (filament, tool) in filament_tools.iter().enumerate() {
        let extruder = tools.extruders[filament];
        if *tool < extruder_tools
            || (sources[*tool].is_none() && sources[extruder].is_none() && by_size.is_none())
            || groups.contains(tool)
        {
            continue;
        }
        groups.push(*tool);
    }
    for tool in &groups {
        let extruder = tools.size_tools[tool - extruder_tools].0;
        let mut modes: Vec<String> = Vec::new();
        let mut at = 0;
        for (index, slot) in slots.iter().enumerate() {
            if slot.extruder == extruder {
                if slot.orig.is_some() && !modes.contains(&slot.variant) {
                    modes.push(slot.variant.clone());
                }
                at = index + 1;
            }
        }
        for variant in modes {
            slots.insert(
                at,
                Slot {
                    extruder,
                    variant,
                    orig: None,
                    tool: *tool,
                },
            );
            at += 1;
        }
    }
    let layout = ids.len();
    let source_layouts: Vec<Option<Layout>> = sources
        .iter()
        .map(|source| source.as_ref().map(Layout::of))
        .collect();
    for key in per_nozzle_keys() {
        // One the project leaves to the default still differs by nozzle where
        // a nozzle's process sets it.
        let missing = || {
            let default = edge_config::reference_defaults().get(key)?;
            let set = |source: &Settings| source.get(key).is_some_and(|own| !same(own, default));
            (sources.iter().flatten().any(set))
                .then(|| edge_config::reference_defaults().texts(key))
                .flatten()
        };
        let Some(plate_values) = settings.texts(key).or_else(missing).map(<[String]>::to_vec)
        else {
            continue;
        };
        if plate_values.is_empty() {
            continue;
        }
        let in_place = keep && plate_values.len() == layout;
        let mut values = Vec::with_capacity(slots.len());
        for slot in &slots {
            let extruder = slot.extruder;
            let mode = fill_mode(&slot.variant);
            if let (Some(Some(source)), Some(Some(own_layout))) =
                (sources.get(slot.tool), source_layouts.get(slot.tool))
                && let Some(own) = source.texts(key).filter(|own| !own.is_empty())
            {
                values.push(own[own_layout.index(own.len(), extruder, mode)].clone());
                continue;
            }
            if let (Some(process), Some(size)) = (by_size, slot.tool.checked_sub(extruder_tools))
                && let Some(own) = process.texts(key)
                && process.texts("print_extruder_id").map(<[_]>::len) == Some(own.len())
                && let (extruder, size) = tools.size_tools[size]
                && let Some(place) =
                    edge_config::variants::place_for(process, extruder, size, mode.name())
                && let Some(value) = own.get(place)
            {
                values.push(value.clone());
                continue;
            }
            let index = match slot.orig {
                _ if !in_place => plate.index(plate_values.len(), extruder, mode),
                None if split => plate.index(plate_values.len(), extruder, mode),
                None => plate.column(plate_values.len(), mode),
                Some(orig) if split || extruder == 0 => orig,
                Some(_) => plate.column(plate_values.len(), mode),
            };
            values.push(plate_values[index].clone());
        }
        settings.insert(key, Value::Many(values));
    }
    if keep && groups.is_empty() {
        return;
    }
    let many = |values: Vec<String>| Value::Many(values);
    let diameters = settings
        .texts("print_extruder_nozzle_diameter")
        .filter(|values| keep && values.len() == layout)
        .map(<[String]>::to_vec);
    settings.insert(
        "print_extruder_nozzle_diameter",
        many(match diameters {
            Some(own) => (slots.iter())
                .map(|slot| {
                    slot.orig
                        .map_or_else(|| "0".to_owned(), |orig| own[orig].clone())
                })
                .collect(),
            None => vec!["0".to_owned()],
        }),
    );
    settings.insert(
        "print_extruder_id",
        many(
            slots
                .iter()
                .map(|slot| (slot.extruder + 1).to_string())
                .collect(),
        ),
    );
    settings.insert(
        "print_extruder_variant",
        many(slots.iter().map(|slot| slot.variant.clone()).collect()),
    );
    if groups.is_empty() {
        return;
    }
    let modes = filament_modes(settings, filament_tools.len());
    let own: Vec<String> = (filament_tools.iter().enumerate())
        .map(|(filament, tool)| {
            let mine: Vec<usize> = (0..slots.len())
                .filter(|s| slots[*s].orig.is_none() && slots[*s].tool == *tool)
                .collect();
            let slot = (mine.iter())
                .find(|s| flow_mode(&slots[**s].variant) == Some(modes[filament]))
                .or(mine.first());
            slot.map_or(-1, |s| *s as i64).to_string()
        })
        .collect();
    settings.insert("nozzle_filament_process_slot", many(own));
}

/// PrintConfig.cpp `process_extruder_slots_differ`: whether an extruder's
/// Standard or High Flow slot holds another value than extruder 1's.
pub(crate) fn slots_differ(settings: &Settings) -> bool {
    let layout = Layout::of(settings);
    if layout.extruder_count() < 2 {
        return false;
    }
    let mut pairs = Vec::new();
    for (slot, id) in layout.ids.iter().enumerate() {
        let Some(mode) = flow_mode(&layout.variants[slot]).filter(|_| *id > 1) else {
            continue;
        };
        if let Some(first) = (0..layout.ids.len())
            .find(|own| layout.ids[*own] == 1 && flow_mode(&layout.variants[*own]) == Some(mode))
        {
            pairs.push((slot, first));
        }
    }
    per_nozzle_keys().any(|key| {
        settings.texts(key).is_some_and(|values| {
            values.len() == layout.ids.len()
                && pairs
                    .iter()
                    .any(|(slot, first)| !same_text(&values[*slot], &values[*first]))
        })
    })
}

/// What each filament's regions print with over the plate's settings,
/// from what [`fill`] worked out (NozzleProcess.cpp `stamp_nozzle_line_widths`,
/// `stamp_nozzle_region_values`, PrintRegion.cpp's first-layer width): its
/// widths, its nozzle's size and its process's region settings, each only
/// where it differs from the plate's. None where nothing was filled. Its
/// speeds the writer reads at the filament's own slot
/// (`edge_config::variants::process_entry`).
pub(crate) fn filament_overrides(
    settings: &Settings,
) -> Result<Option<Vec<BTreeMap<String, String>>>, Failure> {
    let Some(tools) = mixed(settings)? else {
        return Ok(None);
    };
    let diameters = &tools.extruder_sizes;
    let count = settings
        .texts("filament_diameter")
        .map_or(0, <[String]>::len);
    let filled = |array: &str| {
        settings
            .texts(array)
            .is_some_and(|values| values.len() == count)
    };
    if count == 0 || !filled("nozzle_outer_wall_line_width") {
        return Ok(None);
    }
    let regions = settings.texts("nozzle_region_values").unwrap_or_default();
    let mut out = Vec::with_capacity(count);
    for filament in 0..count {
        let mut own = BTreeMap::new();
        for (array, key) in WIDTH_ARRAYS {
            // Support is laid with the object's width by the support's
            // own filament (`support_filament`), not a region's.
            if key == "support_line_width" {
                continue;
            }
            let Some(value) = settings
                .texts(array)
                .and_then(|values| values.get(filament))
            else {
                continue;
            };
            let plate = plate_width(settings, key);
            if !same_text(value, plate) {
                own.insert(key.to_owned(), value.clone());
            }
        }
        // Flow, bridges and widths given as a share are of the nozzle the
        // filament prints from; every stage reads the first nozzle's size.
        let size = tools.sizes[filament];
        if (size - diameters[0]).abs() > 1e-9 {
            own.insert("nozzle_diameter".to_owned(), size_text(size));
        }
        if let Some(entry) = regions.get(filament) {
            for line in entry.lines() {
                let Some((key, value)) = line.split_once(" = ") else {
                    continue;
                };
                let differs = settings
                    .get(key)
                    .is_none_or(|plate| !same_text(&joined(plate), value));
                if differs && !crate::spiral::forces(settings, key)? {
                    own.insert(key.to_owned(), value.to_owned());
                }
            }
        }
        out.push(own);
    }
    Ok(Some(out))
}

/// Whether a plate prints from nozzles of two sizes at all, `used` being
/// the filaments (from 1) that print (Print.cpp
/// `uses_multiple_nozzle_diameters`).
pub(crate) fn two_sizes(settings: &Settings, used: &[usize]) -> Result<bool, Failure> {
    let Some(tools) = mixed(settings)? else {
        return Ok(false);
    };
    let mut sizes = used.iter().map(|filament| tools.size_of(*filament));
    let first = sizes.next().unwrap_or(0.0);
    Ok(sizes.any(|size| (size - first).abs() > EPSILON))
}

/// The size of the nozzle each of `filaments`, from 0, prints from, where they
/// are rack nozzles of two sizes on a printer whose rack hotends count as
/// extruders; else none: what the prime tower's place is worked out with
/// (WipeTowerEstimate.cpp).
pub(crate) fn rack_sizes(settings: &Settings, filaments: &[usize]) -> Result<Vec<f64>, Failure> {
    let used: Vec<usize> = filaments.iter().map(|filament| filament + 1).collect();
    if !settings.hotends_as_extruders()? || !two_sizes(settings, &used)? {
        return Ok(Vec::new());
    }
    Ok(mixed(settings)?.map_or_else(Vec::new, |tools| {
        used.iter()
            .map(|filament| tools.size_of(*filament))
            .collect()
    }))
}

/// The nozzle `filament` (from 1) prints from, as the changes of its
/// process name it: "nozzle T2".
pub(crate) fn nozzle_of(settings: &Settings, filament: usize) -> String {
    let nozzles = settings.texts("nozzle_diameter").map_or(1, <[String]>::len);
    let tool = (filament.checked_sub(1))
        .and_then(|at| extruders_of(settings, nozzles).get(at).copied())
        .unwrap_or(0);
    format!("nozzle {}", crate::nozzle_edits::nozzle_id(tool))
}

/// The nozzle each of `filaments` (from 1) prints from, as messages name
/// it, and its diameter; none where the printer does not say.
pub(crate) fn nozzles_of(
    settings: &Settings,
    filaments: &[usize],
) -> Result<Vec<(String, f64)>, Failure> {
    let diameters = settings.floats("nozzle_diameter")?.unwrap_or_default();
    let tools = mixed(settings)?;
    let sides = crate::pipeline::groups_onto_nozzles(settings);
    let single =
        diameters.len() < 2 || settings.flag("single_extruder_multi_material")? == Some(true);
    Ok((filaments.iter())
        .filter_map(|filament| {
            let extruder = match &tools {
                Some(tools) => tools.extruders.get(filament.checked_sub(1)?).copied()?,
                None if single => 0,
                None => edge_config::variants::process_extruder(
                    settings,
                    diameters.len(),
                    filament.checked_sub(1)?,
                ),
            };
            let size = match &tools {
                Some(tools) => tools.size_of(*filament),
                None => diameters.get(extruder).copied().flatten()?,
            };
            let name = if single {
                String::new()
            } else {
                tool_name(extruder, sides)
            };
            Some((name, size))
        })
        .collect())
}

/// The layer heights a nozzle of `diameter` lays well
/// (AdaptiveLayerMerge.cpp `adaptive_layer_height_range`).
pub(crate) fn nozzle_range(diameter: f64) -> (f64, f64) {
    (0.2 * diameter, 0.7 * diameter)
}

/// The layer heights `filament` (from 1) may be laid at from its nozzle:
/// its extruder's own limits within the nozzle's, unless they leave no
/// window. They are its extruder's own nozzle's, so a rack nozzle of
/// another size has none (AdaptiveLayerMerge.cpp
/// `adaptive_layer_height_range_for_nozzle`, `extruder_limits_apply`:
/// measured on h2c3_ms8_2111_pn, a 0.8 rack nozzle on the 0.4 printer laid
/// as slabs of 0.4 mm).
fn height_range(settings: &Settings, tools: &Tools, filament: usize) -> (f64, f64) {
    let extruder = (filament.checked_sub(1))
        .and_then(|index| tools.extruders.get(index))
        .copied()
        .unwrap_or(0);
    let diameter = tools.size_of(filament);
    let window = nozzle_range(diameter);
    let (mut min, mut max) = window;
    let limits_apply = tools
        .extruder_sizes
        .get(extruder)
        .is_some_and(|own| (own - diameter).abs() < EPSILON);
    let limit = |key: &str| -> Option<f64> {
        (settings.floats(key).ok().flatten()?.get(extruder).copied())
            .flatten()
            .filter(|own| limits_apply && *own > EPSILON)
    };
    if let Some(own) = limit("min_layer_height") {
        min = min.max(own);
    }
    if let Some(own) = limit("max_layer_height") {
        max = max.min(own);
    }
    if min > max + EPSILON {
        window
    } else {
        (min, max)
    }
}

/// The highest layer `filament` (from 1) can be laid in, by its nozzle and
/// its extruder's limits; no limit on a printer of one size.
pub(crate) fn highest_layer(settings: &Settings, filament: usize) -> Result<f64, Failure> {
    Ok(mixed(settings)?.map_or(f64::INFINITY, |tools| {
        height_range(settings, &tools, filament).1
    }))
}

/// The thinnest layer `filament` (from 1) can be laid in, by its nozzle and
/// its extruder's limit (`adaptive_layer_height_range_for_filament`).
pub(crate) fn lowest_layer(settings: &Settings, filament: usize) -> Result<f64, Failure> {
    if let Some(tools) = mixed(settings)? {
        return Ok(height_range(settings, &tools, filament).0);
    }
    let at = filament.saturating_sub(1);
    let sizes = settings.floats("nozzle_diameter")?.unwrap_or_default();
    let extruder = (extruders_of(settings, sizes.len()).get(at)).map_or(0, |own| *own);
    let of = |own: &[Option<f64>], at: usize| own.get(at).copied().flatten();
    let size = of(&sizes, extruder).or(of(&sizes, 0)).unwrap_or(0.4);
    let (window, highest) = nozzle_range(size);
    // By filament where filaments share a nozzle and there is one for each.
    let limit = |key: &str| -> Result<Option<f64>, Failure> {
        let own = settings.floats(key)?.unwrap_or_default();
        let filaments = settings
            .texts("filament_diameter")
            .map_or(0, <[String]>::len);
        let by_filament = own.len() == filaments
            && (own.len() != sizes.len()
                || settings.flag("single_extruder_multi_material")? == Some(true));
        Ok(of(&own, if by_filament { at } else { extruder }).filter(|own| *own > EPSILON))
    };
    let lowest = limit("min_layer_height")?.map_or(window, |own| window.max(own));
    let highest = limit("max_layer_height")?.map_or(highest, |own| highest.min(own));
    Ok(if lowest > highest + EPSILON {
        window
    } else {
        lowest
    })
}

/// The lowest whole number of `base` layers within `range`, as a height
/// (AdaptiveLayerMerge.cpp `adaptive_first_reachable_slab`).
fn reachable_slab(range: (f64, f64), base: f64) -> Option<f64> {
    (1..)
        .map(|count| f64::from(count) * base)
        .take_while(|height| *height <= range.1 + EPSILON)
        .find(|height| *height >= range.0 - EPSILON)
}

/// Where a plate's layer height does not suit its nozzles of two sizes, what
/// the person is told (AdaptiveLayerMerge.cpp
/// `mixed_plate_layer_height_issues`, Print.cpp `validate`): the finest
/// nozzle prints the layer height as it is, a larger one whole multiples of
/// it, and either may fall outside what its nozzle lays well. `used` are the
/// filaments, from 1, that print.
pub(crate) fn layer_height_notes(
    settings: &Settings,
    used: &[usize],
    layer_height: f64,
    names: Names,
) -> Result<Vec<String>, Failure> {
    let Some(tools) = mixed(settings)? else {
        return Ok(Vec::new());
    };
    let mut sizes: Vec<(f64, usize)> = Vec::new();
    let mut used = used.to_vec();
    used.sort_unstable();
    for filament in used {
        let size = tools.size_of(filament);
        if sizes.iter().all(|(of, _)| (of - size).abs() >= EPSILON) {
            sizes.push((size, filament));
        }
    }
    if sizes.len() < 2 || layer_height <= EPSILON {
        return Ok(Vec::new());
    }
    sizes.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut notes = Vec::new();
    for (place, (size, filament)) in sizes.iter().enumerate() {
        let (min, max) = height_range(settings, &tools, *filament);
        let filament = names.of(*filament);
        let (nozzle, height) = (size_text(*size), size_text(layer_height));
        let range = format!("{} to {} mm", size_text(min), size_text(max));
        if place == 0 {
            if layer_height < min - EPSILON || layer_height > max + EPSILON {
                notes.push(format!(
                    "layer_height \"{height}\": outside the {range} of the finest nozzle on the \
                     plate (filament {filament}, {nozzle} mm); with nozzles of two sizes the \
                     layer height is the finest nozzle's"
                ));
            }
        } else if reachable_slab((min, max), layer_height).is_none() {
            notes.push(format!(
                "layer_height \"{height}\": filament {filament} prints from a {nozzle} mm nozzle, \
                 which lays {range}, and no whole number of layers fits in that"
            ));
        }
    }
    Ok(notes)
}

/// A prime tower that is not laid in slabs (`crate::bambu_tower::slabs`)
/// stands on the finest nozzle's layers and every filament purges at their
/// height: what the person is told where that is a height
/// one of the nozzles does not lay well (Print.cpp `validate`,
/// `tower_ladder_off`). `used` are the filaments, from 1, that print.
pub(crate) fn thin_tower_note(
    settings: &Settings,
    used: &[usize],
    layer_height: f64,
    names: Names,
) -> Result<Option<String>, Failure> {
    let Some(tools) = mixed(settings)? else {
        return Ok(None);
    };
    if !two_sizes(settings, used)? {
        return Ok(None);
    }
    let mut used = used.to_vec();
    used.sort_unstable();
    Ok(used.into_iter().find_map(|filament| {
        let (min, max) = height_range(settings, &tools, filament);
        (layer_height < min - EPSILON || layer_height > max + EPSILON).then(|| {
            format!(
                "The prime tower prints every filament at the layer height of {} mm. Filament \
                 {} prints with a {} mm nozzle, whose layer height range is {}-{} mm. Its \
                 prime tower lines may be weak and the tower may lean or fall. Use a layer height \
                 inside every nozzle's range, or check the tower in a test print.",
                size_text(layer_height),
                names.of(filament),
                size_text(tools.size_of(filament)),
                size_text(min),
                size_text(max),
            )
        })
    }))
}

/// Something that prints: its filaments, from 1, and how far above the
/// bottom of its object it starts, in mm.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Printing {
    pub filaments: Vec<usize>,
    pub from: f64,
}

/// What nozzles of two sizes make of the first layer.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct FirstLayer {
    /// The height it prints at instead of the one set.
    pub raised: Option<f64>,
    /// What the person is told.
    pub note: Option<String>,
    /// Whether it is too thin for a nozzle that prints on the bed, unless
    /// that lays a slab there ([`crate::bed_slabs`]).
    pub thin: bool,
}

/// The first layer of a plate printed from nozzles of two sizes
/// (AdaptiveLayerMerge.cpp `mixed_plate_bed_first_layer`, which
/// `Print::apply` sizes the plate's `initial_layer_print_height` by): where
/// only the larger nozzle prints on the bed, the layer is half its
/// diameter, or the highest from there down to a quarter that the finer
/// nozzle's parts clear, when that is higher than the one set. `first` is
/// the height set and `raft` whether the plate prints one, whose filament
/// is whichever is in hand.
///
/// Where the finer nozzle prints on the bed too and the layer is too thin
/// for the larger, the larger one's first layers are laid as one slab where a
/// whole number of layers makes one (`crate::slabs`).
pub(crate) fn first_layer(
    settings: &Settings,
    printing: &[Printing],
    first: f64,
    raft: bool,
) -> Result<FirstLayer, Failure> {
    let as_set = FirstLayer::default();
    let Some(tools) = mixed(settings)?.filter(|tools| !tools.one_size) else {
        return Ok(as_set);
    };
    let filaments = || printing.iter().flat_map(|one| &one.filaments).copied();
    // On an automatic map a filament is on a known nozzle only where one
    // was chosen for it.
    let mode = settings
        .text("filament_map_mode")
        .unwrap_or("Auto For Flush");
    let chosen = settings
        .texts("filament_nozzle_assignment")
        .unwrap_or_default();
    let placed = |filament: usize| {
        (chosen.get(filament.wrapping_sub(1)))
            .and_then(|nozzle| nozzle.trim().parse::<usize>().ok())
            .is_some_and(|nozzle| (1..=2).contains(&nozzle))
    };
    // Only a printer that shares its filaments out has such a map; on a
    // toolchanger each filament's tool is known (`map_unknown`).
    let known = crate::rack::hand_set(mode) || !crate::pipeline::groups_onto_nozzles(settings);
    if raft || (!known && !filaments().all(placed)) {
        return Ok(as_set);
    }
    let size_of = |filament: usize| tools.size_of(filament);
    let (finest, widest) = filaments()
        .map(size_of)
        .fold((f64::INFINITY, 0.0_f64), |(low, high), size| {
            (low.min(size), high.max(size))
        });
    if first <= 0.0 || finest <= EPSILON || widest <= finest + EPSILON {
        return Ok(as_set);
    }
    // What prints below a height, and the finest nozzle among it.
    let below = |height: f64| {
        (printing.iter())
            .filter(move |one| one.from < height - EPSILON)
            .flat_map(|one| &one.filaments)
            .copied()
    };
    let on_bed = |height: f64| below(height).map(size_of).fold(f64::INFINITY, f64::min);
    let bed = on_bed(first);
    if !bed.is_finite() {
        return Ok(as_set);
    }
    if bed > finest + EPSILON {
        let hundredths = |of: f64| (bed * of).round() as i32;
        let raised = (hundredths(25.0)..=hundredths(50.0))
            .rev()
            .map(|step| f64::from(step) * 0.01)
            .take_while(|height| *height > first + EPSILON)
            .find(|height| (on_bed(*height) - bed).abs() <= EPSILON);
        if let Some(height) = raised {
            return Ok(FirstLayer {
                raised: Some(height),
                note: Some(format!(
                    "The first layer prints at {} mm instead of {} mm: only the {} mm nozzle prints \
                     on the bed, and a layer that thin does not stick well from it. The {} mm \
                     nozzle starts above the first layer.",
                    size_text(height),
                    size_text(first),
                    size_text(bed),
                    size_text(finest)
                )),
                thin: false,
            });
        }
    }
    // Too thin for a nozzle on the bed.
    let thin = below(first).any(|filament| first < nozzle_range(size_of(filament)).0 - EPSILON);
    Ok(FirstLayer {
        raised: None,
        note: None,
        thin,
    })
}

/// How a filament's walls are laid on a plate where a larger nozzle takes
/// several layers together ([`crate::slabs`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Laying {
    pub nozzle: f64,
    pub range: crate::slabs::Range,
    /// How many layers it takes together: 1 where it prints every one.
    pub size: usize,
}

impl Laying {
    /// Whether a layer of `height` is thinner than the nozzle can lay.
    pub(crate) fn too_thin(&self, height: f64) -> bool {
        height < self.range.min - EPSILON
    }
}

/// The filaments (from 1) of a whole plate, which how a nozzle lays any of
/// its objects goes by.
#[derive(Clone, Debug, Default)]
pub(crate) struct OnPlate {
    /// Every one that prints.
    pub used: Vec<usize>,
    /// Those that lay walls: the finest nozzle among them is the one the
    /// others are measured by (PrintObject.cpp `plate_wall_filament_ids`).
    pub walls: Vec<usize>,
}

/// How each of `walls`, the filaments that lay the walls of objects of
/// `layer_height`, lays them where some nozzle takes several layers
/// together; none where every one prints every layer. `plate` is what
/// prints beside them (PrintObject.cpp `compute_adaptive_merge_groups`).
pub(crate) fn merging(
    settings: &Settings,
    plate: &OnPlate,
    walls: &[usize],
    layer_height: f64,
) -> Result<Option<Vec<Laying>>, Failure> {
    let merges = |layings: &Vec<Laying>| layings.iter().any(|laying| laying.size > 1);
    Ok(layings(settings, plate, walls, layer_height)?.filter(merges))
}

/// How the regions of a plate are laid, and what to say of it.
#[derive(Debug, Default)]
pub(crate) struct Merging {
    /// As [`merging`] has it, one for each region.
    pub layings: Option<Vec<Laying>>,
    pub notes: Vec<String>,
}

/// What a region of a plate prints in, for [`merging_regions`].
pub(crate) struct Printed {
    /// The filament of its inner walls.
    pub walls: usize,
    /// Every one it prints in.
    pub all: Vec<usize>,
    /// Whether its walls are in a mix that is not laid by shares
    /// (`crate::sublayers`): each layer is a turn of it then, so none are taken
    /// together that the nozzle can lay alone (PrintObject.cpp
    /// `compute_adaptive_merge_groups`: "is never banded"). Ones too thin for
    /// it the reference lays all the same, thinner than the nozzle can; here
    /// they are a slab, and that is a turn.
    pub by_layer: bool,
}

/// The same for regions. Not as the reference, which goes by the inner walls'
/// nozzle alone and so has a 0.4 mm nozzle lay outer walls 0.4 mm high: a
/// region takes no more layers together than every nozzle it prints from
/// can lay, and one that no two layers are left for prints layer by layer,
/// like a region whose walls are the finer nozzle's.
pub(crate) fn merging_regions(
    settings: &Settings,
    plate: &OnPlate,
    regions: &[Printed],
    layer_height: f64,
    names: Names,
) -> Result<Merging, Failure> {
    let walls: Vec<usize> = regions.iter().map(|region| region.walls).collect();
    let (Some(mut layings), Some(tools)) = (
        merging(settings, plate, &walls, layer_height)?,
        mixed(settings)?,
    ) else {
        return Ok(Merging::default());
    };
    let mut notes: Vec<String> = Vec::new();
    for (laying, region) in layings.iter_mut().zip(regions) {
        if region.by_layer && !laying.too_thin(layer_height) {
            laying.size = 1;
        }
        let Printed { walls, all, .. } = region;
        // The lowest any finer nozzle it prints from lays.
        let finer = (all.iter())
            .filter(|filament| tools.size_of(**filament) < tools.size_of(*walls) - EPSILON)
            .map(|filament| (*filament, height_range(settings, &tools, *filament).1))
            .reduce(|low, one| if one.1 < low.1 { one } else { low });
        let Some((finer, highest)) =
            finer.filter(|(_, highest)| laying.size > 1 && *highest < laying.range.max - EPSILON)
        else {
            continue;
        };
        let most = ((highest + EPSILON) / layer_height).floor().max(1.0) as usize;
        let alone = laying.size;
        laying.size = alone.min(most);
        laying.range = crate::slabs::Range {
            // One layer alone may be left over: the larger nozzle lays it
            // thin, as it does beside finer walls.
            min: laying.range.min.min(layer_height),
            max: highest,
        };
        if laying.size < alone {
            let note = format!(
                "Filament {} ({} mm nozzle) and filament {} ({} mm nozzle) print the same part: it \
                 is laid {} mm at a time instead of {} mm, as the finer nozzle's lines are at most \
                 {} mm high. To print it in thicker layers, set all its features to filaments of \
                 the {} mm nozzle",
                names.of(*walls),
                size_text(laying.nozzle),
                names.of(finer),
                size_text(tools.size_of(finer)),
                size_text(laying.size as f64 * layer_height),
                size_text(alone as f64 * layer_height),
                size_text(highest),
                size_text(laying.nozzle),
            );
            if !notes.contains(&note) {
                notes.push(note);
            }
        }
    }
    Ok(Merging {
        layings: Some(layings).filter(|all| all.iter().any(|laying| laying.size > 1)),
        notes,
    })
}

/// The same whether or not one takes layers together; none where all that
/// prints is of one nozzle size.
pub(crate) fn layings(
    settings: &Settings,
    plate: &OnPlate,
    walls: &[usize],
    layer_height: f64,
) -> Result<Option<Vec<Laying>>, Failure> {
    use crate::slabs::{Range, band_of_height, band_size, ladder_range};
    let Some(tools) = mixed(settings)? else {
        return Ok(None);
    };
    if !two_sizes(settings, &plate.used)? {
        return Ok(None);
    }
    let size_of = |filament: usize| tools.size_of(filament);
    let finest = (plate.walls.iter())
        .map(|filament| size_of(*filament))
        .fold(f64::INFINITY, f64::min);
    if !finest.is_finite() {
        return Ok(None);
    }
    let heights = settings.texts(OWN_LAYER_HEIGHT);
    let layings = (walls.iter())
        .map(|filament| {
            let nozzle = size_of(*filament);
            let (min, max) = height_range(settings, &tools, *filament);
            let limits = Range { min, max };
            let range = ladder_range(limits, nozzle, finest, layer_height);
            // A process chosen for the larger nozzle says how high it lays.
            let own = (heights.and_then(|heights| heights.get(filament.checked_sub(1)?)))
                .and_then(|height| height.trim().parse::<f64>().ok())
                .filter(|height| *height > EPSILON && nozzle > finest + EPSILON);
            let size = match own {
                Some(height) if layer_height > EPSILON => {
                    band_of_height(height, layer_height, range)
                }
                _ => band_size(nozzle, finest, layer_height, range),
            };
            Laying {
                nozzle,
                range,
                size,
            }
        })
        .collect();
    Ok(Some(layings))
}

/// Refuses what is not laid right yet on a plate whose larger nozzle takes
/// several layers together: each by its name, with the filament and its
/// slabs.
pub(crate) fn not_with_slabs(
    layings: &[Laying],
    filaments: &[usize],
    layer_height: f64,
    what: &str,
    names: Names,
) -> Failure {
    let (laying, filament) = (layings.iter().zip(filaments))
        .max_by_key(|(laying, _)| laying.size)
        .map_or((None, 0), |(laying, filament)| {
            (Some(laying), names.of(*filament))
        });
    let (nozzle, size) = laying.map_or((0.0, 1), |laying| (laying.nozzle, laying.size));
    format!(
        "nozzles of two sizes: filament {filament} prints from the {} mm nozzle, which lays {size} \
         layers at a time as slabs of {:.2} mm beside the finer nozzle; {what} is not done with \
         such slabs yet; no G-code was written",
        size_text(nozzle),
        size as f64 * layer_height,
    )
    .into()
}

/// The diameter of the nozzle each filament prints from, on a printer
/// whose nozzles differ in size; none on any other.
pub(crate) fn filament_sizes(settings: &Settings) -> Result<Option<Vec<f64>>, Failure> {
    Ok(mixed(settings)?.map(|tools| tools.sizes))
}

/// What the prime tower reads, where every filament is set to one nozzle
/// of a printer whose nozzles differ in size: the settings with all
/// nozzles of that size, as each of the tower's widths is of the nozzle of
/// the filament it is for (WipeTower.cpp `set_extruder`,
/// `nozzle_diameter_for_filament`). None where the settings serve as they
/// are.
///
/// On a toolchanger with the reference's Type 2 tower, the finest nozzle
/// among the filaments that print (`used`, from 1): the reference
/// lays the tower's structure at that one's width and each purge at its own
/// nozzle's ([`tower_nozzles`]; WipeTower2.cpp `set_extruder`).
pub(crate) fn tower_view(settings: &Settings, used: &[usize]) -> Result<Option<Settings>, Failure> {
    let Some(tools) = mixed(settings)?.filter(|tools| !tools.one_size) else {
        return Ok(None);
    };
    let bambus = edge_tower::is_bambu_tower(settings);
    let size = if bambus || crate::pipeline::groups_onto_nozzles(settings) {
        let Some(size) = tools.sizes.first().copied() else {
            return Ok(None);
        };
        if tools.sizes.iter().any(|other| (other - size).abs() > 1e-6) {
            return Ok(None);
        }
        size
    } else {
        let finest =
            (used.iter().map(|filament| tools.size_of(*filament))).fold(f64::MAX, f64::min);
        if finest == f64::MAX {
            return Ok(None);
        }
        finest
    };
    let mut view = settings.clone();
    let extruders = tools.extruder_sizes.len();
    view.insert(
        "nozzle_diameter",
        Value::Many(vec![size_text(size); extruders]),
    );
    Ok(Some(view))
}

/// The nozzle each filament prints from on a toolchanger with nozzles of
/// different sizes, for its tower's rams and purges (see [`tower_view`]).
pub(crate) fn tower_nozzles(settings: &Settings) -> Result<Vec<f64>, Failure> {
    if crate::pipeline::groups_onto_nozzles(settings) {
        return Ok(Vec::new());
    }
    Ok(mixed(settings)?
        .filter(|tools| !tools.one_size)
        .map_or_else(Vec::new, |tools| tools.sizes))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reference(path: &str) -> String {
        let root =
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../reference/EdgeSlicer");
        std::fs::read_to_string(root.join(path)).unwrap()
    }

    /// The quoted names between `start` and the next `};` of a C++ source.
    fn quoted(text: &str, start: &str) -> Vec<String> {
        let body = &text[text.find(start).unwrap()..];
        let body = &body[..body.find("};").unwrap()];
        body.split('"')
            .skip(1)
            .step_by(2)
            .map(str::to_owned)
            .collect()
    }

    fn profiles() -> std::path::PathBuf {
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../reference/EdgeSlicer/resources/profiles")
    }

    #[test]
    fn per_nozzle_keys_are_the_references() {
        let config = reference("src/libslic3r/PrintConfig.cpp");
        let mut all = quoted(
            &config,
            "const std::vector<std::string>& process_flow_variant_options()",
        );
        let wide = quoted(&config, "static const std::set<std::string> print_wide");
        all.retain(|key| !wide.contains(key));
        assert_eq!(all, PER_NOZZLE_KEYS);
    }

    #[test]
    fn region_keys_are_the_references() {
        let preset = reference("src/libslic3r/Preset.cpp");
        let process = quoted(
            &preset,
            "static std::vector<std::string> s_Preset_print_options {",
        );
        let ours: Vec<&str> = region_keys().collect();
        let theirs: Vec<&str> = (crate::regions::REGION_KEYS.iter().copied())
            .filter(|key| process.iter().any(|own| own == key))
            .filter(|key| {
                !crate::features::KEYS.contains(key)
                    && !key.starts_with("nozzle_")
                    && !PER_NOZZLE_KEYS.contains(key)
                    && !WIDTH_KEYS.contains(key)
                    && !META.contains(key)
            })
            .collect();
        assert_eq!(ours, theirs);
        assert!(ours.contains(&"top_shell_layers"));
    }

    /// An H2D project's settings, as the reference's command line has them
    /// before its defaults: the 0.4 printer and process, two filaments, the
    /// right nozzle set to `right`.
    fn h2d(right: &str, map: [&str; 2]) -> Settings {
        let vendor = Vendor::open(&profiles(), "BBL").unwrap();
        let mut settings = vendor
            .resolve(Kind::Machine, "Bambu Lab H2D 0.4 nozzle")
            .unwrap();
        settings.overlay(
            &vendor
                .resolve(Kind::Process, "0.20mm Standard @BBL H2D")
                .unwrap(),
        );
        let many =
            |items: &[&str]| Value::Many(items.iter().map(|item| (*item).to_owned()).collect());
        settings.insert(
            "print_settings_id",
            Value::One("0.20mm Standard @BBL H2D".into()),
        );
        settings.insert("nozzle_diameter", many(&["0.4", right]));
        settings.insert("filament_diameter", many(&["1.75", "1.75"]));
        settings.insert("filament_map", many(&map));
        settings.insert("filament_map_mode", Value::One("Manual".into()));
        settings
    }

    #[test]
    fn the_second_size_prints_with_its_own_process() {
        let mut settings = h2d("0.6", ["1", "2"]);
        let notes = fill(&mut settings, Some(&profiles()), &[]).unwrap();
        assert!(
            notes[0].contains("'0.30mm Standard @BBL H2D 0.6 nozzle'"),
            "{notes:?}"
        );
        let texts = |key: &str| settings.texts(key).unwrap().to_vec();
        assert_eq!(texts("nozzle_outer_wall_line_width"), ["0.42", "0.62"]);
        assert_eq!(texts("nozzle_initial_layer_line_width"), ["0.5", "0.62"]);
        assert_eq!(
            texts("inner_wall_speed"),
            ["300", "600", "600", "300", "300", "300", "300"]
        );
        assert_eq!(settings.text("process_extruder_values"), Some("1"));
        let regions = texts("nozzle_region_values");
        assert!(regions[0].contains("top_shell_layers = 5"), "{regions:?}");
        assert!(regions[1].contains("top_shell_layers = 3"), "{regions:?}");
        let own = filament_overrides(&settings).unwrap().unwrap();
        assert!(own[0].is_empty(), "{:?}", own[0]);
        assert_eq!(own[1]["outer_wall_line_width"], "0.62");
        assert_eq!(own[1]["nozzle_diameter"], "0.6");
        assert_eq!(own[1]["top_shell_layers"], "3");
        // The speeds are read at its own slot (Right, Standard), not at its
        // number's.
        assert_eq!(inner_wall_speed(&settings, 1), ["300"]);
    }

    /// The reference's warning (Print.cpp `tower_ladder_off`), where the
    /// larger nozzle cannot purge at one of the finer one's layers.
    #[test]
    fn a_tower_too_thin_for_a_nozzle_is_told_of() {
        let mut settings = h2d("0.8", ["1", "2"]);
        settings.insert("min_layer_height", many(&["0.08", "0.16"]));
        settings.insert("max_layer_height", many(&["0.28", "0.56"]));
        fill(&mut settings, Some(&profiles()), &[]).unwrap();
        let note = |used: &[usize], height: f64| {
            thin_tower_note(&settings, used, height, Names::default()).unwrap()
        };
        let thin = note(&[1, 2], 0.12).unwrap();
        assert!(
            thin.contains(
                "Filament 2 prints with a 0.8 mm nozzle, whose layer height range is 0.16-0.56 mm"
            ),
            "{thin}"
        );
        assert_eq!(note(&[1, 2], 0.2), None);
        assert_eq!(note(&[2], 0.12), None);
        assert!((highest_layer(&settings, 1).unwrap() - 0.28).abs() < 1e-9);
        assert!((highest_layer(&settings, 2).unwrap() - 0.56).abs() < 1e-9);
    }

    fn many(items: &[&str]) -> Value {
        Value::Many(items.iter().map(|item| (*item).to_owned()).collect())
    }

    /// A Snapmaker U1's settings, four filaments on its four tools, its
    /// nozzles set to `sizes` in the project.
    fn u1(sizes: [&str; 4]) -> Settings {
        let vendor = Vendor::open(&profiles(), "Snapmaker").unwrap();
        let mut settings = vendor
            .resolve(Kind::Machine, "Snapmaker U1 (0.4 nozzle)")
            .unwrap();
        let process = "0.20mm Standard @Snapmaker U1 (0.4 nozzle)";
        settings.overlay(&vendor.resolve(Kind::Process, process).unwrap());
        settings.insert("print_settings_id", Value::One(process.into()));
        settings.insert("filament_diameter", many(&["1.75"; 4]));
        settings.insert("nozzle_diameter_override", many(&sizes));
        crate::nozzle_set::settle(&mut settings).unwrap();
        settings
    }

    fn outer_speed(settings: &Settings, filament: usize) -> Vec<String> {
        edge_config::variants::process_for(settings, filament)
            .texts("outer_wall_speed")
            .unwrap()
            .to_vec()
    }

    /// A U1 with a 0.2 mm nozzle beside its 0.4 mm ones, its plate on a
    /// process for the 0.2: that one's lines are as wide as it says, not
    /// halved as if it were for the preset's 0.4.
    #[test]
    fn a_process_for_the_finest_nozzle_keeps_its_widths_there() {
        let mut settings = u1(["0", "0.2", "0", "0"]);
        let vendor = Vendor::open(&profiles(), "Snapmaker").unwrap();
        let process = "0.10mm High Quality @Snapmaker U1 (0.2 nozzle)";
        settings.overlay(&vendor.resolve(Kind::Process, process).unwrap());
        settings.insert("print_settings_id", Value::One(process.into()));
        settings.remove("print_compatible_printers");
        fill(&mut settings, Some(&profiles()), &[]).unwrap();
        let widths = settings.texts("nozzle_inner_wall_line_width").unwrap();
        assert_eq!(widths[1], "0.22");
        assert_ne!(widths[0], "0.22");
        assert_eq!(named_size(process), Some(0.2));
        assert_eq!(named_size("My own process"), None);
        assert_eq!(named_size("Bambu Lab H2D 0.4 nozzle"), Some(0.4));
    }

    /// One 0.6 nozzle on a U1, as the reference prints it (0.62 mm walls
    /// on tool 3, the others as they were).
    #[test]
    fn a_toolchangers_nozzle_prints_with_a_process_of_its_size() {
        let mut settings = u1(["0", "0", "0.6", "0"]);
        let plate = outer_speed(&settings, 0);
        // No map set by hand is asked for: a filament is on its own tool.
        let notes = fill(&mut settings, Some(&profiles()), &[]).unwrap();
        let picked = "0.18mm Standard @Snapmaker U1 (0.6 nozzle)";
        assert!(
            notes[0].contains(&format!("T3 (0.6 mm) uses '{picked}'")),
            "{notes:?}"
        );
        let texts = |key: &str| settings.texts(key).unwrap().to_vec();
        assert_eq!(
            texts("nozzle_outer_wall_line_width"),
            ["0.42", "0.42", "0.62", "0.42"]
        );
        // The bands of a locked zigzag, which the project says nothing of,
        // are as wide as the nozzle.
        assert!(settings.get("skin_infill_line_width").is_none());
        for band in ["skin", "skeleton"] {
            let widths = texts(&format!("nozzle_{band}_infill_line_width"));
            assert_eq!(widths, ["100%"; 4], "{band}");
        }
        // The process's value for each flow becomes one for each tool and flow.
        assert_eq!(
            texts("print_extruder_id"),
            ["1", "1", "2", "2", "3", "3", "4", "4"]
        );
        let own = Vendor::open(&profiles(), "Snapmaker")
            .unwrap()
            .resolve(Kind::Process, picked)
            .unwrap();
        assert_eq!(
            outer_speed(&settings, 2)[0],
            own.texts("outer_wall_speed").unwrap()[0]
        );
        for filament in [0, 1, 3] {
            assert_eq!(outer_speed(&settings, filament)[0], plate[0]);
        }
        let own = filament_overrides(&settings).unwrap().unwrap();
        assert!(!own[2].is_empty());
        assert!([0, 1, 3].iter().all(|filament| own[*filament].is_empty()));
        // Its tower stands at the finest nozzle's width, each purge in it
        // at its own nozzle's.
        let view = tower_view(&settings, &[1, 3]).unwrap().unwrap();
        assert_eq!(view.texts("nozzle_diameter").unwrap(), ["0.4"; 4]);
        assert_eq!(tower_nozzles(&settings).unwrap(), [0.4, 0.4, 0.6, 0.4]);
    }

    /// The process made for a U1 with nozzles of two sizes gives its widths
    /// as shares: each filament's are of the nozzle it prints from.
    #[test]
    fn widths_given_as_a_share_are_of_each_filaments_nozzle() {
        let vendor = Vendor::open(&profiles(), "Snapmaker").unwrap();
        let mut settings = vendor
            .resolve(Kind::Machine, "Snapmaker U1 (0.4+0.6 nozzle)")
            .unwrap();
        let process = "0.20mm Standard @Snapmaker U1 (0.4+0.6 nozzle)";
        settings.overlay(&vendor.resolve(Kind::Process, process).unwrap());
        settings.insert("print_settings_id", Value::One(process.into()));
        settings.insert("filament_diameter", many(&["1.75"; 4]));
        assert_eq!(settings.text("outer_wall_line_width"), Some("105%"));
        fill(&mut settings, Some(&profiles()), &[]).unwrap();
        let own = filament_overrides(&settings).unwrap().unwrap();
        let sizes = own.iter().map(|own| own.get("nozzle_diameter"));
        let coarse = Some("0.6".to_owned());
        assert!(sizes.eq([None, None, coarse.as_ref(), coarse.as_ref()]));
        assert!(
            own.iter()
                .all(|own| !own.contains_key("outer_wall_line_width"))
        );
    }

    /// With a process of the person's own on the plate, the other size's is
    /// picked by the one it inherits, and with one that stands alone by the
    /// printers it is for.
    #[test]
    fn a_persons_own_process_leaves_the_other_size_its_own() {
        let picked = "0.18mm Standard @Snapmaker U1 (0.6 nozzle)";
        let filled = |change: &dyn Fn(&mut Settings)| {
            let mut settings = u1(["0", "0.6", "0", "0"]);
            settings.insert("print_settings_id", Value::One("My process".into()));
            settings.remove("compatible_printers");
            settings.remove("print_compatible_printers");
            change(&mut settings);
            let notes = fill(&mut settings, Some(&profiles()), &[]).unwrap();
            let widths = settings.texts("nozzle_outer_wall_line_width").unwrap();
            (notes, widths[1].clone())
        };
        let (notes, width) = filled(&|settings| {
            settings.insert(
                "inherits_group",
                many(&["0.20mm Standard @Snapmaker U1 (0.4 nozzle)", "", ""]),
            );
        });
        assert!(notes[0].contains(picked), "{notes:?}");
        assert_eq!(width, "0.62");
        let (notes, width) = filled(&|settings| {
            settings.insert(
                "print_compatible_printers",
                many(&["Snapmaker U1 (0.4 nozzle)"]),
            );
        });
        assert!(notes[0].contains(picked), "{notes:?}");
        assert_eq!(width, "0.62");
        // Made for no nozzle in particular: the plate's, scaled.
        let (notes, width) = filled(&|_| ());
        assert!(notes.is_empty(), "{notes:?}");
        assert_eq!(width, "0.63");
    }

    /// What is offered for a nozzle is what a slice takes when it is named.
    #[test]
    fn what_is_offered_for_a_nozzle_is_followed() {
        let offers = |settings: &Settings| {
            let asked = NozzleProcesses::of(settings).unwrap().unwrap();
            (
                asked.by_hand_only,
                asked.offers(&profiles(), &[], &|_| false).unwrap(),
            )
        };
        let mut settings = h2d("0.6", ["1", "2"]);
        settings.insert("layer_height", Value::One("0.24".into()));
        let (by_hand_only, offered) = offers(&settings);
        assert!(!by_hand_only);
        assert!(offered[0].plates && offered[0].picked.is_none());
        // Every process made for the nozzle's size, whatever its layers
        // and whether the plate's is one of them.
        assert_eq!(
            offered[0].choices,
            [
                "0.08mm Extra Fine @BBL H2D",
                "0.12mm Fine @BBL H2D",
                "0.16mm Balanced Quality @BBL H2D",
                "0.16mm Standard @BBL H2D",
                "0.20mm Balanced Strength @BBL H2D",
                "0.20mm Standard @BBL H2D",
                "0.24mm Standard @BBL H2D",
            ]
        );
        let strong = "0.24mm Balanced Strength @BBL H2D 0.6 nozzle";
        assert_eq!(
            offered[1],
            NozzleOffer {
                plates: false,
                picked: Some("0.30mm Standard @BBL H2D 0.6 nozzle".into()),
                choices: vec![
                    "0.18mm Balanced Quality @BBL H2D 0.6 nozzle".into(),
                    strong.into(),
                    "0.30mm Standard @BBL H2D 0.6 nozzle".into(),
                ],
                own: Vec::new(),
            }
        );
        settings.insert("layer_height", Value::One("0.2".into()));
        assert_eq!(offers(&settings).1, offered);
        // Its layer height sizes that nozzle's slabs.
        let mut named = settings.clone();
        named.insert("nozzle_process_presets", many(&["", strong]));
        fill(&mut named, Some(&profiles()), &[]).unwrap();
        assert_eq!(named.texts(OWN_LAYER_HEIGHT).unwrap(), ["0", "0.24"]);
        // Picked for its size it says nothing of the layers.
        let mut picked = settings.clone();
        picked.insert(OWN_LAYER_HEIGHT, many(&["0", "0.24"]));
        fill(&mut picked, Some(&profiles()), &[]).unwrap();
        assert!(picked.get(OWN_LAYER_HEIGHT).is_none());
        // Put on the nozzles while slicing: shared out first.
        settings.insert("filament_map_mode", Value::One("Auto For Flush".into()));
        assert!(!offers(&settings).0);
        fill(&mut settings, Some(&profiles()), &[]).unwrap();
        assert!(take_unsettled(&mut settings));
        // Nozzles of the preset's size print with the plate's process, and
        // each can be given another.
        let alike = NozzleProcesses::of(&h2d("0.4", ["1", "2"]))
            .unwrap()
            .unwrap();
        assert!(!alike.mixed && !alike.by_hand_only);
        let both = alike.offers(&profiles(), &[], &|_| false).unwrap();
        assert!(both.iter().all(|offer| *offer == offered[0]));
        // One made for the size and offered for the printer is one too.
        let more = alike
            .offers(&profiles(), &[], &|name| {
                name == "0.20mm Standard @BBL X1C" || name == strong
            })
            .unwrap();
        assert_eq!(more[0].choices.len(), offered[0].choices.len() + 1);
        // None on a printer of one nozzle.
        let mut one = h2d("0.4", ["1", "2"]);
        one.insert("nozzle_diameter", many(&["0.4"]));
        assert_eq!(NozzleProcesses::of(&one).unwrap(), None);
        // A 0.4 nozzle beside 0.6 ones, at 0.2 mm.
        let vendor = Vendor::open(&profiles(), "Snapmaker").unwrap();
        let mut settings = u1(["0", "0.4", "0", "0"]);
        for (kind, name) in [
            (Kind::Machine, "Snapmaker U1 (0.6 nozzle)"),
            (Kind::Process, "0.18mm Standard @Snapmaker U1 (0.6 nozzle)"),
        ] {
            settings.overlay(&vendor.resolve(kind, name).unwrap());
            settings.insert(edge_config::user::id_key(kind), Value::One(name.into()));
        }
        settings.insert("layer_height", Value::One("0.2".into()));
        settings.insert("nozzle_diameter_override", many(&["0", "0.4", "0", "0"]));
        crate::nozzle_set::settle(&mut settings).unwrap();
        let offered = offers(&settings).1;
        assert!([0, 2, 3].iter().all(|nozzle| offered[*nozzle].plates));
        let standard = "0.20mm Standard @Snapmaker U1 (0.4 nozzle)";
        let quality = "0.20mm High Quality @Snapmaker U1 (0.4 nozzle)";
        assert_eq!(offered[1].picked.as_deref(), Some(standard));
        assert_eq!(offered[1].choices.len(), 8);
        for name in [
            "0.08mm Standard @Snapmaker U1 (0.4 nozzle)",
            "0.10mm Color Mixing @Snapmaker U1 (0.4 nozzle)",
            quality,
            standard,
        ] {
            assert!(offered[1].choices.iter().any(|own| own == name), "{name}");
        }
        for (named, prints) in [("", standard), (standard, standard), (quality, quality)] {
            let mut settings = settings.clone();
            settings.insert("nozzle_process_presets", many(&["", named, "", ""]));
            let notes = fill(&mut settings, Some(&profiles()), &[]).unwrap();
            assert_eq!(notes.len(), usize::from(named.is_empty()), "{notes:?}");
            let own = vendor.resolve(Kind::Process, prints).unwrap();
            assert_eq!(
                outer_speed(&settings, 1)[0],
                own.texts("outer_wall_speed").unwrap()[0],
                "{prints}"
            );
        }
        // Sizes set in the project count, all of one size too.
        let mut all = u1(["0"; 4]);
        all.insert("nozzle_diameter_override", many(&["0.6"; 4]));
        all.insert("layer_height", Value::One("0.24".into()));
        let (by_hand_only, offered) = offers(&all);
        assert!(!by_hand_only);
        assert_eq!(offered.len(), 4);
        for offer in offered {
            assert_eq!(offer.choices, offers(&all).1[0].choices);
            assert!(!offer.plates);
        }
    }

    /// One of the person's own processes is offered for the nozzles of the
    /// size it is made for, or of any where it is made for none, and prints
    /// with its own values and layers.
    #[test]
    fn a_persons_own_process_is_offered_and_followed() {
        let vendor = Vendor::open(&profiles(), "BBL").unwrap();
        let base = "0.30mm Standard @BBL H2D 0.6 nozzle";
        let mut mine = vendor.resolve(Kind::Process, base).unwrap();
        mine.insert("layer_height", Value::One("0.2".into()));
        mine.insert("wall_loops", Value::One("5".into()));
        let made = |name: &str, printers: &[&str], fits| OwnProcess {
            name: name.into(),
            settings: mine.clone(),
            printers: printers.iter().map(|name| (*name).to_owned()).collect(),
            fits,
        };
        let own = [
            made("Mine", &["Bambu Lab H2D 0.6 nozzle"], false),
            made("Any", &[], true),
            made(
                "Another printer's",
                &["Bambu Lab X1 Carbon 0.6 nozzle"],
                false,
            ),
        ];
        let mut settings = h2d("0.6", ["1", "2"]);
        settings.insert("layer_height", Value::One("0.1".into()));
        let offers = NozzleProcesses::of(&settings).unwrap().unwrap();
        let offers = offers.offers(&profiles(), &own, &|_| true).unwrap();
        assert_eq!(offers[0].own, ["Any"]);
        assert_eq!(offers[1].own, ["Any", "Mine"]);
        // Named, it has to be there.
        settings.insert("nozzle_process_presets", many(&["", "Mine"]));
        let said = fill(&mut settings.clone(), Some(&profiles()), &[])
            .unwrap_err()
            .to_string();
        assert!(said.contains("nor one of your own"), "{said}");
        let given = [("Mine".to_owned(), mine)];
        fill(&mut settings, Some(&profiles()), &given).unwrap();
        assert_eq!(settings.texts(OWN_LAYER_HEIGHT).unwrap(), ["0", "0.2"]);
        let regions = settings.texts("nozzle_region_values").unwrap();
        assert!(
            regions.iter().any(|own| own.contains("wall_loops")),
            "{regions:?}"
        );
        let shown = NozzleProcess::of(&settings, Some(&profiles()), &given, 1).unwrap();
        assert_eq!(shown.name.as_deref(), Some("Mine"));
        assert_eq!(shown.base().text("wall_loops"), Some("5"));
    }

    /// A filament put on another tool prints with that tool's process, at
    /// the flow it is set to.
    #[test]
    fn a_filament_put_on_another_tool_takes_its_nozzle() {
        let mut settings = u1(["0", "0", "0.6", "0"]);
        let plate = settings.texts("outer_wall_speed").unwrap().to_vec();
        settings.insert("filament_nozzle_assignment", many(&["3", "0", "1", "0"]));
        settings.insert(
            "filament_volume_type",
            many(&["standard", "high_flow", "standard", "standard"]),
        );
        fill(&mut settings, Some(&profiles()), &[]).unwrap();
        assert_eq!(
            settings.texts("nozzle_outer_wall_line_width").unwrap(),
            ["0.62", "0.42", "0.42", "0.42"]
        );
        // Standard and High Flow are the two columns of the plate's process.
        assert_eq!(outer_speed(&settings, 1)[0], plate[1]);
        assert_eq!(outer_speed(&settings, 2)[0], plate[0]);
        assert_ne!(plate[0], plate[1]);
    }

    /// Put on other tools and renumbered (`crate::tool_space`), everything
    /// is as if each filament had been on its own tool from the start.
    #[test]
    fn renumbered_filaments_read_as_those_of_their_tools() {
        let filled = |colours: [&str; 4], flows: [&str; 4], assigned: &[&str]| {
            let mut settings = u1(["0", "0", "0.6", "0"]);
            settings.insert("filament_colour", many(&colours));
            settings.insert("filament_volume_type", many(&flows));
            settings.insert("filament_nozzle_assignment", many(assigned));
            for key in [
                "wall_filament",
                "sparse_infill_filament",
                "solid_infill_filament",
            ] {
                settings.insert(key, Value::One("1".into()));
            }
            fill(&mut settings, Some(&profiles()), &[]).unwrap();
            settings
        };
        let (std, high) = ("standard", "high_flow");
        let mut placed = filled(
            ["#1", "#2", "#3", "#4"],
            [std, std, high, std],
            &["3", "0", "1", "0"],
        );
        crate::tool_space::renumber(&mut placed, &[2, 1, 0, 3]);
        let own = filled(["#3", "#2", "#1", "#4"], [high, std, std, std], &[]);
        let differ: Vec<&str> = (own.iter())
            .filter(|(key, value)| placed.get(key) != Some(*value))
            .map(|(key, _)| key)
            .collect();
        // What nothing names a filament for prints in filament 1, on tool 3.
        assert_eq!(
            differ,
            [
                "solid_infill_filament",
                "sparse_infill_filament",
                "wall_filament"
            ]
        );
        assert_eq!(placed.iter().count(), own.iter().count());
    }

    #[test]
    fn nozzles_all_of_another_size_take_its_process() {
        let mut settings = u1(["0.6"; 4]);
        fill(&mut settings, Some(&profiles()), &[]).unwrap();
        assert_eq!(
            settings.texts("nozzle_outer_wall_line_width").unwrap(),
            ["0.62"; 4]
        );
        let mut settings = u1(["0.4"; 4]);
        assert!(
            fill(&mut settings, Some(&profiles()), &[])
                .unwrap()
                .is_empty()
        );
    }

    /// The nozzles changed in the printer's own setting, the process left
    /// as it was: the reference prints with its process of 0.6 mm nozzles
    /// (walls 0.62 mm wide), and so does this. Without the profiles to
    /// tell a process's size by, it is said.
    #[test]
    fn a_process_of_another_size_than_the_nozzles_gives_way() {
        let changed = || {
            let mut settings = u1(["0"; 4]);
            settings.insert("nozzle_diameter", many(&["0.6"; 4]));
            settings
        };
        let mut settings = changed();
        fill(&mut settings, Some(&profiles()), &[]).unwrap();
        assert_eq!(
            settings.texts("nozzle_outer_wall_line_width").unwrap(),
            ["0.62"; 4]
        );
        let mut settings = changed();
        let notes = fill(&mut settings, None, &[]).unwrap();
        assert!(
            matches!(&notes[..], [note] if note.starts_with("nozzle_diameter: the nozzles are 0.6 mm")),
            "{notes:?}"
        );
        let mut settings = u1(["0"; 4]);
        assert!(fill(&mut settings, None, &[]).unwrap().is_empty());
        assert!(settings.get("nozzle_outer_wall_line_width").is_none());
    }

    /// What the writer lays a filament's inner walls at.
    fn inner_wall_speed(settings: &Settings, filament: usize) -> Vec<String> {
        edge_config::variants::process_for(settings, filament)
            .texts("inner_wall_speed")
            .unwrap()
            .to_vec()
    }

    /// A filament the map puts on the other nozzle takes that nozzle's
    /// process; the reference takes its number's nozzle when there are no
    /// more filaments than nozzles (work/tower/mix, h2_mix_21_nt).
    #[test]
    fn widths_follow_the_filament_map() {
        let mut settings = h2d("0.6", ["2", "1"]);
        fill(&mut settings, Some(&profiles()), &[]).unwrap();
        assert_eq!(
            settings.texts("nozzle_outer_wall_line_width").unwrap(),
            ["0.62", "0.42"]
        );
    }

    #[test]
    fn what_is_not_done_is_refused() {
        let said = fill(&mut h2d("0.6", ["1", "2"]), None, &[])
            .unwrap_err()
            .to_string();
        assert!(said.contains("--profiles"), "{said}");
        // No process of the printer is made for 0.5 mm nozzles.
        let said = fill(&mut h2d("0.5", ["1", "2"]), Some(&profiles()), &[])
            .unwrap_err()
            .to_string();
        assert!(said.contains("Right (T2) has a 0.5 mm nozzle"), "{said}");
        // Nozzles of one size: nothing is filled.
        let mut same = h2d("0.4", ["1", "2"]);
        assert!(fill(&mut same, Some(&profiles()), &[]).unwrap().is_empty());
        assert!(same.get("nozzle_outer_wall_line_width").is_none());
    }

    fn edit(settings: &mut Settings, entries: &[&str]) {
        settings.insert("nozzle_process_edits", many(entries));
    }

    /// The reference's command line with the same entries
    /// (Snapmaker_Orca.cpp l.4124): a nozzle that prints with the plate's
    /// process changes what its entry says and nothing else, on a printer
    /// whose nozzles are of one size too.
    #[test]
    fn a_nozzles_own_changes_lie_over_the_plates_process() {
        let mut settings = u1(["0"; 4]);
        let plate = outer_speed(&settings, 0);
        edit(
            &mut settings,
            &["T2\nouter_wall_line_width = 0.5\nouter_wall_speed = 60,70\nwall_loops = 4"],
        );
        // No profiles are read for it.
        assert_eq!(
            fill(&mut settings, None, &[]).unwrap(),
            Vec::<String>::new()
        );
        assert_eq!(outer_speed(&settings, 1)[0], "60");
        for filament in [0, 2, 3] {
            assert_eq!(outer_speed(&settings, filament)[0], plate[0]);
        }
        // As the slice goes on with them.
        let mut complete = edge_config::reference_defaults().clone();
        complete.overlay(&settings);
        let settings = complete;
        let own = filament_overrides(&settings).unwrap().unwrap();
        assert_eq!(
            own[1],
            BTreeMap::from([
                ("outer_wall_line_width".to_owned(), "0.5".to_owned()),
                ("wall_loops".to_owned(), "4".to_owned()),
            ])
        );
        assert!([0, 2, 3].iter().all(|filament| own[*filament].is_empty()));
        // The tower is as with nozzles that are alike.
        assert!(tower_view(&settings, &[1, 2]).unwrap().is_none());
        assert!(tower_nozzles(&settings).unwrap().is_empty());
    }

    /// Changes lie over the process picked for the nozzle's size.
    #[test]
    fn a_nozzles_own_changes_lie_over_the_process_of_its_size() {
        let mut settings = u1(["0", "0", "0.6", "0"]);
        let mut changed = settings.clone();
        edit(&mut changed, &["T3\nouter_wall_speed = 60,70"]);
        fill(&mut settings, Some(&profiles()), &[]).unwrap();
        fill(&mut changed, Some(&profiles()), &[]).unwrap();
        assert_eq!(outer_speed(&changed, 2)[0], "60");
        assert_eq!(
            inner_wall_speed(&changed, 2),
            inner_wall_speed(&settings, 2)
        );
        for key in ["nozzle_outer_wall_line_width", "nozzle_region_values"] {
            assert_eq!(changed.texts(key), settings.texts(key), "{key}");
        }
    }

    /// An H2D's process has a place for each nozzle. A change is taken from
    /// the nozzle's own, which the slice reads, and from the first one's,
    /// where the reference's window writes it.
    #[test]
    fn a_change_for_the_right_nozzle_is_read_from_either_place() {
        let filled = |entry: &str| {
            let mut settings = h2d("0.4", ["1", "2"]);
            edit(&mut settings, &[entry]);
            fill(&mut settings, None, &[]).unwrap();
            settings
        };
        let plain = h2d("0.4", ["1", "2"]);
        let lists = plain.texts("outer_wall_speed").unwrap().to_vec();
        let ids = plain.texts("print_extruder_id").unwrap();
        assert_eq!(lists.len(), ids.len());
        for place in [0, ids.iter().position(|id| id == "2").unwrap()] {
            let mut entry = lists.clone();
            entry[place] = "61".into();
            let settings = filled(&format!("T2\nouter_wall_speed = {}", entry.join(",")));
            assert_eq!(outer_speed(&settings, 1)[0], "61", "place {place}");
            assert_eq!(outer_speed(&settings, 0)[0], lists[0], "place {place}");
        }
    }

    /// On an automatic map the settings are the plate's process for nozzles
    /// of the size it is made for, to share the filaments out with.
    #[test]
    fn an_automatic_map_is_worked_out_with_the_plates_process() {
        for size in ["0.4", "0.6"] {
            let mut settings = h2d(size, ["1", "2"]);
            settings.insert("filament_map_mode", Value::One("Auto For Flush".into()));
            edit(&mut settings, &["T2\nwall_loops = 4"]);
            assert!(fill(&mut settings, None, &[]).unwrap().is_empty());
            assert!(take_unsettled(&mut settings));
            assert!(!take_unsettled(&mut settings));
            assert_eq!(settings.texts("nozzle_diameter").unwrap(), ["0.4", "0.4"]);
            assert!(settings.get("nozzle_process_edits").is_none());
            assert!(filament_overrides(&settings).unwrap().is_none());
        }
        let mut by_hand = h2d("0.6", ["1", "2"]);
        fill(&mut by_hand, Some(&profiles()), &[]).unwrap();
        assert!(!take_unsettled(&mut by_hand));
    }

    /// What cannot be followed is said, and the plate's process printed.
    #[test]
    fn changes_that_are_not_followed_are_said() {
        let mut settings = u1(["0"; 4]);
        edit(
            &mut settings,
            &[
                "T2\nlayer_height = 0.1\nwall_loops = 4",
                "T7\nwall_loops = 4",
            ],
        );
        let notes = fill(&mut settings, None, &[]).unwrap();
        assert!(
            notes[0].contains("layer_height is one setting"),
            "{notes:?}"
        );
        assert!(notes[1].contains("the changes for T7"), "{notes:?}");

        // A process that is nowhere: the plate's, as the reference's command
        // line prints it.
        let mut settings = u1(["0"; 4]);
        settings.insert("nozzle_process_presets", many(&["", "gone", "", ""]));
        let notes = fill(&mut settings, Some(&profiles()), &[]).unwrap();
        assert!(notes[0].contains("T2 prints with the plate's"), "{notes:?}");
    }

    /// The desktop app's pages: what a nozzle prints with, and its changes
    /// written so that a slice reads them back.
    #[test]
    fn a_nozzles_process_is_shown_changed_and_read_back() {
        for (settings, nozzle) in [(h2d("0.4", ["1", "2"]), 1), (u1(["0"; 4]), 2)] {
            let process = NozzleProcess::of(&settings, Some(&profiles()), &[], nozzle).unwrap();
            assert_eq!(process.name, None);
            let flows = process.base().texts("outer_wall_speed").unwrap().len();
            assert_eq!(flows, 2);
            assert!(process.changes(process.base()).iter().next().is_none());
            let mut edited = process.base().clone();
            edited.insert("outer_wall_speed", many(&["61", "62"]));
            edited.insert("wall_loops", Value::One("5".into()));
            let changes = process.changes(&edited);
            assert_eq!(changes.iter().count(), 2);
            let mut edits = NozzleEdits::default();
            edits.put(&crate::nozzle_edits::nozzle_id(nozzle), changes.clone());
            let read = NozzleEdits::read(&edits.stored());
            assert_eq!(read, edits);
            let again = process.with(read.get(&crate::nozzle_edits::nozzle_id(nozzle)).unwrap());
            assert_eq!(again.texts("outer_wall_speed").unwrap(), ["61", "62"]);
            let mut sliced = settings.clone();
            sliced.insert("nozzle_process_edits", Value::Many(edits.stored()));
            fill(&mut sliced, Some(&profiles()), &[]).unwrap();
            assert_eq!(outer_speed(&sliced, nozzle)[0], "61");
        }
        let other =
            NozzleProcess::of(&u1(["0", "0", "0.6", "0"]), Some(&profiles()), &[], 2).unwrap();
        assert_eq!(
            other.name.as_deref(),
            Some("0.18mm Standard @Snapmaker U1 (0.6 nozzle)")
        );
    }

    /// An H2C whose right rack holds 0.4 and 0.6 nozzles, filament 1
    /// pinned to 0.6 on the right: it prints with the 0.6 process picked
    /// for its size, from slots of its own after the right extruder's, as
    /// the reference writes it (work/tower/h2c3, h2c3_mix2_211_pn: the same
    /// `print_extruder_id`, `inner_wall_speed` and widths in its file).
    #[test]
    fn a_rack_size_prints_with_its_own_process() {
        let vendor = Vendor::open(&profiles(), "BBL").unwrap();
        let mut settings = vendor
            .resolve(Kind::Machine, "Bambu Lab H2C 0.4 nozzle")
            .unwrap();
        settings.overlay(
            &vendor
                .resolve(Kind::Process, "0.20mm Standard @BBL H2C")
                .unwrap(),
        );
        let many =
            |items: &[&str]| Value::Many(items.iter().map(|item| (*item).to_owned()).collect());
        settings.insert(
            "print_settings_id",
            Value::One("0.20mm Standard @BBL H2C".into()),
        );
        settings.insert("filament_diameter", many(&["1.75", "1.75", "1.75"]));
        settings.insert("filament_map", many(&["2", "1", "1"]));
        settings.insert("filament_map_mode", Value::One("Manual".into()));
        settings.insert(
            "extruder_rack_nozzle_override",
            many(&["", "0.4,0.6,0.4,0.6"]),
        );
        settings.insert("filament_rack_nozzle_diameter", many(&["0.6", "0", "0"]));
        settings.insert("nozzle_filament_process_slot", many(&["1", "1", "1"]));
        let notes = fill(&mut settings, Some(&profiles()), &[]).unwrap();
        assert!(
            notes[0].contains("T2:0.6 (0.6 mm) uses '0.30mm Standard @BBL H2C 0.6 nozzle'"),
            "{notes:?}"
        );
        let texts = |key: &str| settings.texts(key).unwrap().to_vec();
        assert_eq!(
            texts("print_extruder_id"),
            ["1", "1", "1", "2", "2", "2", "2"]
        );
        assert_eq!(
            texts("inner_wall_speed"),
            ["300", "600", "600", "300", "300", "300", "600"]
        );
        assert_eq!(texts("nozzle_filament_process_slot"), ["5", "-1", "-1"]);
        assert_eq!(
            texts("nozzle_outer_wall_line_width"),
            ["0.62", "0.42", "0.42"]
        );
        let own = filament_overrides(&settings).unwrap().unwrap();
        assert_eq!(own[0]["nozzle_diameter"], "0.6");
        assert_eq!(own[0]["outer_wall_line_width"], "0.62");
        // The left's filaments keep their widths and read their own slot's
        // speeds (Left, Standard), not their number's.
        assert!(!own[1].contains_key("outer_wall_line_width"), "{own:?}");
        assert_eq!(inner_wall_speed(&settings, 1), ["300"]);
        // Nothing pinned: every filament prints 0.4 and nothing is filled.
        let mut plain = settings.clone();
        plain.insert("filament_rack_nozzle_diameter", many(&["0"]));
        assert!(mixed(&plain).unwrap().is_none());
    }

    /// A process made for no size in particular, with values for each: a
    /// filament on a rack nozzle prints with those of that nozzle's size,
    /// not of its extruder's (NozzleProcess.cpp `process_diameter_slot`).
    #[test]
    fn a_rack_size_prints_with_the_values_for_its_size() {
        let vendor = Vendor::open(&profiles(), "BBL").unwrap();
        let mut settings = vendor
            .resolve(Kind::Machine, "Bambu Lab H2C 0.4 nozzle")
            .unwrap();
        let process = vendor.resolve(Kind::Process, "0.20mm Standard @BBL H2C");
        settings.overlay(&process.unwrap());
        for (key, value) in [
            ("filament_diameter", many(&["1.75", "1.75", "1.75"])),
            ("filament_map", many(&["2", "1", "2"])),
            ("filament_volume_type", many(&["high_flow"])),
            ("filament_rack_nozzle_diameter", many(&["0.6", "0", "0.4"])),
            ("extruder_rack_nozzle_override", many(&["", "0.4,0.6"])),
            ("process_flow_support", many(&["standard", "high_flow"])),
            ("print_extruder_id", many(&["0", "0", "0", "0"])),
            (
                "print_extruder_variant",
                many(&["Direct Drive Standard", "Direct Drive High Flow"].repeat(2)),
            ),
            (
                "print_extruder_nozzle_diameter",
                many(&["0.4", "0.4", "0.6", "0.6"]),
            ),
            ("outer_wall_speed", many(&["61", "62", "81", "82"])),
        ] {
            settings.insert(key, value);
        }
        settings.insert("print_settings_id", Value::One("Mine".into()));
        settings.insert("filament_map_mode", Value::One("Manual".into()));
        settings.remove("compatible_printers");
        let notes = fill(&mut settings, Some(&profiles()), &[]).unwrap();
        assert!(notes.is_empty(), "{notes:?}");
        let texts = |key: &str| settings.texts(key).unwrap().to_vec();
        assert_eq!(texts("print_extruder_id"), ["1", "1", "2", "2", "2", "2"]);
        assert_eq!(
            texts("outer_wall_speed"),
            ["61", "62", "61", "62", "81", "82"]
        );
        assert_eq!(texts("nozzle_filament_process_slot"), ["5", "-1", "-1"]);
        let read = |filament| {
            let own = edge_config::variants::process_for(&settings, filament);
            own.text("outer_wall_speed").unwrap().to_owned()
        };
        assert_eq!([0, 1, 2].map(read), ["82", "61", "61"]);
    }

    /// A setting the project leaves to its default is still the nozzle's
    /// where the nozzle's own process sets it: the U1's process for 0.6 mm
    /// says how fast bridges inside are laid, the one for 0.4 mm does not.
    #[test]
    fn a_nozzles_process_sets_what_the_plates_leaves_to_the_default() {
        let mut settings = u1(["0", "0.6", "0", "0"]);
        settings.remove("internal_bridge_speed");
        fill(&mut settings, Some(&profiles()), &[]).unwrap();
        let read = |filament| {
            let own = edge_config::variants::process_for(&settings, filament);
            own.text("internal_bridge_speed").unwrap().to_owned()
        };
        assert_eq!([0, 1, 2].map(read), ["150%", "100%", "150%"]);
    }

    #[test]
    fn the_first_layer_is_sized_for_the_nozzle_on_the_bed() {
        // Filament 1 on the 0.6 nozzle, filament 2 on the 0.4.
        let settings = h2d("0.6", ["2", "1"]);
        let part = |filament: usize, from: f64| Printing {
            filaments: vec![filament],
            from,
        };
        let layer =
            |parts: &[Printing], first: f64| first_layer(&settings, parts, first, false).unwrap();
        // Only the 0.6 nozzle on the bed: half its diameter.
        let raised = layer(&[part(1, 0.0), part(2, 3.0)], 0.2);
        assert_eq!(raised.raised, Some(0.3));
        assert!(raised.note.unwrap().contains("0.3 mm instead of 0.2 mm"));
        // The finer one's part starts below that: the highest it clears.
        let raised = layer(&[part(1, 0.0), part(2, 0.25)], 0.2);
        assert_eq!(raised.raised, Some(0.25));
        // Already as high, or the finer nozzle on the bed too.
        assert_eq!(layer(&[part(1, 0.0), part(2, 3.0)], 0.3).raised, None);
        assert_eq!(
            layer(&[part(1, 0.0), part(2, 0.0)], 0.2),
            FirstLayer::default()
        );
        // Too thin for the 0.6 (from 0.12 mm up).
        let thin = layer(&[part(1, 0.0), part(2, 0.0)], 0.1);
        assert_eq!(thin.raised, None);
        assert!(thin.thin && thin.note.is_none());
        // The finer nozzle alone on the bed; a raft; one size only.
        assert_eq!(
            layer(&[part(2, 0.0), part(1, 3.0)], 0.2),
            FirstLayer::default()
        );
        let both = [part(1, 0.0), part(2, 3.0)];
        assert_eq!(
            first_layer(&settings, &both, 0.2, true).unwrap(),
            FirstLayer::default()
        );
        assert_eq!(layer(&both[..1], 0.2), FirstLayer::default());
        // An automatic map: only where every filament's nozzle was chosen.
        let mut auto = settings.clone();
        auto.insert("filament_map_mode", Value::One("Auto For Flush".into()));
        assert_eq!(first_layer(&auto, &both, 0.2, false).unwrap().raised, None);
        auto.insert(
            "filament_nozzle_assignment",
            Value::Many(vec!["2".into(), "1".into()]),
        );
        assert_eq!(
            first_layer(&auto, &both, 0.2, false).unwrap().raised,
            Some(0.3)
        );
    }

    #[test]
    fn a_layer_height_a_nozzle_cannot_lay_is_said() {
        let settings = h2d("0.6", ["1", "2"]);
        let notes =
            |height: f64| layer_height_notes(&settings, &[1, 2], height, Names::default()).unwrap();
        assert!(notes(0.2).is_empty(), "{:?}", notes(0.2));
        let said = notes(0.3);
        assert!(said[0].contains("finest nozzle"), "{said:?}");
        assert!(
            layer_height_notes(&settings, &[1], 0.3, Names::default())
                .unwrap()
                .is_empty(),
            "one size only"
        );
        assert_eq!(reachable_slab((0.16, 0.56), 0.1), Some(0.2));
        assert_eq!(reachable_slab((0.16, 0.28), 0.15), None);
    }

    #[test]
    fn a_larger_nozzle_takes_layers_together() {
        let mut settings = h2d("0.6", ["1", "2"]);
        let many =
            |items: &[&str]| Value::Many(items.iter().map(|item| (*item).to_owned()).collect());
        // 0.6 / 0.4 is 1.4999... in doubles, so the ratio rounds to one
        // layer, as in the reference: at 0.2 mm the 0.6 nozzle prints every
        // layer, whatever its ceiling.
        settings.insert("max_layer_height", many(&["0.28", "0.42"]));
        let on = |filaments: &[usize]| OnPlate {
            used: filaments.to_vec(),
            walls: filaments.to_vec(),
        };
        let both = on(&[1, 2]);
        assert_eq!(merging(&settings, &both, &[1, 2], 0.2).unwrap(), None);
        // 0.08 mm layers are thinner than the 0.6 nozzle's floor (0.12):
        // laid two at a time.
        let layings = merging(&settings, &both, &[1, 2], 0.08).unwrap().unwrap();
        assert_eq!((layings[0].size, layings[1].size), (1, 2));
        let said =
            not_with_slabs(&layings, &[1, 2], 0.08, "a prime tower", Names::default()).to_string();
        assert!(
            said.contains("filament 2 prints from the 0.6 mm nozzle") && said.contains("0.16 mm"),
            "{said}"
        );
        // Filaments that have changed places are called by their own numbers.
        let swapped = Names::new(Some(&[1, 0]));
        let said = not_with_slabs(&layings, &[1, 2], 0.08, "a prime tower", swapped).to_string();
        assert!(said.contains("filament 1 prints"), "{said}");
        // All on one nozzle: nothing to merge.
        assert_eq!(merging(&settings, &on(&[2]), &[2], 0.08).unwrap(), None);
    }

    #[test]
    fn a_filament_reads_its_own_extruders_slot() {
        let layout = Layout {
            ids: vec![1, 1, 1, 2, 2, 2, 2],
            variants: [
                "Standard",
                "High Flow",
                "E3D High Flow",
                "Standard",
                "High Flow",
                "TPU High Flow",
                "E3D High Flow",
            ]
            .iter()
            .map(|kind| format!("Direct Drive {kind}"))
            .collect(),
            flow_support: Vec::new(),
        };
        assert_eq!(layout.extruder_count(), 2);
        assert_eq!(
            layout.index(7, 1, fill_mode("Direct Drive TPU High Flow")),
            3
        );
        assert_eq!(
            layout.index(7, 1, fill_mode("Direct Drive E3D High Flow")),
            4
        );
        assert_eq!(layout.index(1, 1, Mode::HighFlow), 0);
    }

    #[test]
    fn the_process_picked_is_of_the_plates_kind_and_height() {
        let candidates = [
            ("0.18mm Fine @BBL H2D 0.6 nozzle".to_owned(), 0.18),
            ("0.30mm Strength @BBL H2D 0.6 nozzle".to_owned(), 0.3),
            ("0.30mm Standard @BBL H2D 0.6 nozzle".to_owned(), 0.3),
            ("0.24mm Standard @BBL H2D 0.6 nozzle".to_owned(), 0.24),
        ];
        let picked = pick(&candidates, 0.2, "0.20mm Standard @BBL H2D").unwrap();
        assert_eq!(picked, "0.24mm Standard @BBL H2D 0.6 nozzle");
        let picked = pick(&candidates, 0.2, "0.20mm Strength @BBL H2D").unwrap();
        assert_eq!(picked, "0.30mm Strength @BBL H2D 0.6 nozzle");
        assert_eq!(quality_word("0.20mm Standard @BBL H2D"), "Standard");
    }

    /// The tower: laid as on a printer of the one size every filament is
    /// set to (work/tower/mix, h2_mix_four_2: 100 % of the reference's
    /// tower lines); with filaments on both sizes the settings serve as
    /// they are, each filament laying at its own nozzle's width
    /// (edge-tower `type1`).
    #[test]
    fn the_tower_takes_the_one_size_the_filaments_print_from() {
        let both = h2d("0.6", ["1", "2"]);
        assert!(tower_view(&both, &[1, 2]).unwrap().is_none());
        let right = h2d("0.6", ["2", "2"]);
        let view = tower_view(&right, &[1, 2]).unwrap().unwrap();
        assert_eq!(view.texts("nozzle_diameter").unwrap(), ["0.6", "0.6"]);
        // Nozzles of one size: nothing to do.
        assert!(
            tower_view(&h2d("0.4", ["1", "2"]), &[1, 2])
                .unwrap()
                .is_none()
        );
    }
}
