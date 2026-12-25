//! A Bambu Lab printer of two nozzles, one to each extruder (the H2D):
//! what its templates are told of which nozzle each filament prints from,
//! and what a change between filaments carries over from one nozzle to the
//! other (GCode.cpp `_do_export`, the "Ultra" placeholder blocks;
//! `set_extruder`, `append_tcr`, `cross_extruder_flush_volume`,
//! `incoming_extruder_retracted_length`, `set_ec_retraction_placeholders`).
//!
//! The grouping itself (which nozzle) is worked out before the writer
//! (edge-engine `grouping`; for copies printed one after another, the
//! plate's own map) and handed over in [`Plate::nozzles`]. On the H2C's
//! rack (one nozzle on the left, six on the right) a filament may print from
//! any nozzle of its extruder's rack: a change between two of them is a
//! rack nozzle change, and the nozzle taken from the rack is flushed of what
//! it last held ([`Held`]). On Bambu's tower the ramming before a change
//! onto another nozzle (`M632` / `M633` inside one extruder's rack) is laid
//! by `bambu_tower`.
//!
//! On a printer of one extruder whose rack hotends count as extruders (the
//! H3C and P3C, [`NozzleMap::hotends`]) every change is one between two
//! hotends: each keeps its filament, so only a hotend that holds another one
//! is flushed ([`Held::cross_flush`]).

use edge_template::{Value, Variables};

use crate::{GcodeError, Layer, NozzleMap, Plate, PrintSettings};

/// Whether a print on a Bambu Lab printer of `s.tools` nozzles can be
/// written: only with the grouping's answer at hand, on two nozzles.
pub(crate) fn check(s: &PrintSettings) -> Result<(), GcodeError> {
    if s.tools > 2 {
        return Err(GcodeError::Unsupported(format!(
            "a Bambu Lab printer of {} nozzles: only two nozzles (the H2D) are written",
            s.tools
        )));
    }
    if s.plate.nozzles.is_none() {
        return Err(GcodeError::Unsupported(
            "a Bambu Lab printer of two nozzles: which nozzle each filament prints from was not \
             worked out for this plate, so the nozzle changes cannot be written"
                .into(),
        ));
    }
    Ok(())
}

/// The print-wide names a two-nozzle printer's templates read, set over
/// [`crate::bambu_vars::single_nozzle`]'s (GCode.cpp `_do_export`):
/// `filament_map` from the grouping, and for each physical extruder the
/// first filament and the first filament not for support it prints, -1
/// for one that prints nothing (`first_filaments`,
/// `first_non_support_filaments`; Bambu Studio's
/// `match_physical_extruder_for_each_filament`), by
/// `physical_extruder_map`. `layers` are the writer's, in print order.
///
/// `initial_nozzle_id` and `initial_no_support_nozzle_id` are the nozzle
/// the first filament prints from, which the start G-code loads and tells
/// the firmware the size of (`M620.10 A1 ... H`, `M983.3 ... A`). Not as the
/// reference with support printing first: it names the first filament
/// there (`initial_no_support_filament_id`) with the nozzle of another,
/// which may be of another size.
pub(crate) fn start(
    variables: &mut Variables,
    map: &NozzleMap,
    layers: &[Layer<'_>],
    first_filament: usize,
) {
    let int = Value::Int;
    let filaments = variables
        .list("filament_colour")
        .map_or(0, <[Value]>::len)
        .max(1);
    let extruders: Vec<Value> = (0..filaments)
        .map(|filament| int(map.extruder(filament) as i64 + 1))
        .collect();
    variables.set_list("filament_map", extruders);
    let nozzles = if map.hotends { 1 } else { 2 };
    by_nozzle_id(variables, map);
    for name in ["initial_nozzle_id", "initial_no_support_nozzle_id"] {
        variables.set(name, int(nozzle_of(map, first_filament) as i64));
    }
    hotend_rates(variables, nozzles);
    // One extruder with a rack: what it prints first is known already.
    if map.hotends {
        return;
    }
    let support = |filament: usize| {
        variables
            .list("filament_is_support")
            .and_then(|list| list.get(filament))
            .is_some_and(|value| matches!(value.to_string().trim(), "1" | "true"))
    };
    let mut first = vec![-1i64; nozzles];
    let mut first_model = vec![-1i64; nozzles];
    for layer in layers {
        let extruder = map.extruder(layer.filament);
        if extruder >= nozzles {
            continue;
        }
        if first[extruder] < 0 {
            first[extruder] = layer.filament as i64;
        }
        if first_model[extruder] < 0 && !support(layer.filament) {
            first_model[extruder] = layer.filament as i64;
        }
    }
    // Logical extruder to physical (`physical_extruder_map`), itself
    // where the map is missing or out of range.
    let physical: Vec<usize> = (0..nozzles)
        .map(|extruder| {
            variables
                .list("physical_extruder_map")
                .and_then(|list| list.get(extruder))
                .and_then(|value| value.to_string().trim().parse::<usize>().ok())
                .filter(|p| *p < nozzles)
                .unwrap_or(extruder)
        })
        .collect();
    let to_physical = |logical: &[i64]| {
        let mut out = vec![int(-1); nozzles];
        for (extruder, filament) in logical.iter().enumerate() {
            out[physical[extruder]] = int(*filament);
        }
        out
    };
    variables.set_list("first_filaments", to_physical(&first));
    variables.set_list("first_non_support_filaments", to_physical(&first_model));
}

/// How fast each extruder's hotend cools and heats, which the change G-code
/// asks for by extruder (`hotend_cooling_rate[filament_map[..] - 1]`, its
/// `SYNC T` waits). A printer preset holds a value to each nozzle variant,
/// so each extruder is given its own variant's (GCode.cpp `_do_export`).
fn hotend_rates(variables: &mut Variables, extruders: usize) {
    let texts: std::collections::HashMap<&str, Vec<String>> = [
        "printer_extruder_id",
        "printer_extruder_variant",
        "extruder_type",
        "extruder_variant_list",
        "nozzle_volume_type",
    ]
    .into_iter()
    .map(|key| {
        let list = variables.list(key).unwrap_or(&[]);
        (key, list.iter().map(ToString::to_string).collect())
    })
    .collect();
    for key in ["hotend_cooling_rate", "hotend_heating_rate"] {
        let Some(list) = variables.list(key).filter(|list| {
            list.len() > extruders && list.len() == texts["printer_extruder_id"].len()
        }) else {
            continue;
        };
        let own = (0..extruders)
            .map(|extruder| {
                let entry = edge_config::variants::extruder_entry(
                    |key| texts.get(key).map_or(&[][..], Vec::as_slice),
                    list.len(),
                    extruder,
                );
                list[entry].clone()
            })
            .collect();
        variables.set_list(key, own);
    }
}

/// On a nozzle rack the templates index each nozzle's diameter and kind by
/// the nozzle's number (`nozzle_diameter_at_nozzle_id[next_nozzle_id]`,
/// `nozzle_volume_types[current_nozzle_id] == "TPU High Flow"`; GCode.cpp
/// `get_nozzle_diameters_by_nozzle_id`,
/// `get_nozzle_volume_types_by_nozzle_id`): each nozzle's own, as a rack may
/// hold nozzles of several sizes and kinds. With one nozzle to each
/// extruder the lists stay what `bambu_vars` gives, an entry to each
/// extruder.
fn by_nozzle_id(variables: &mut Variables, map: &NozzleMap) {
    if map.rack.is_empty() {
        return;
    }
    let (diameters, kinds) = (map.rack.iter())
        .map(|(diameter, kind)| (Value::text(diameter.clone()), Value::text(kind.clone())))
        .unzip();
    variables.set_list("nozzle_diameter_at_nozzle_id", diameters);
    variables.set_list("nozzle_volume_types", kinds);
}

/// The nozzle a filament prints from, by number (`filament_nozzle_map`),
/// or its extruder's where the map names none. On the H2D the two are the
/// same; on the H2C's rack an extruder has several.
fn nozzle_of(map: &NozzleMap, filament: usize) -> usize {
    map.nozzle(filament)
}

/// Whether a change from `from` to `to` goes between two nozzles of one
/// extruder's rack (the H2C's): a rack nozzle change.
pub(crate) fn rack_change(map: &NozzleMap, from: usize, to: usize) -> bool {
    map.extruder(from) == map.extruder(to) && nozzle_of(map, from) != nozzle_of(map, to)
}

/// The filament paths of a Bambu Lab printer with several (GCode.cpp
/// `track_retraction_per_path`, Bambu Studio's
/// `Extruder::retracted_slot_id`): a rack's hotends where they count as
/// extruders (H3C, P3C), else the extruders (H2D, H2C, X2D; the nozzles of
/// the H2C's rack are all on its right one). The filaments of one path share
/// a retraction, and what a change pushes on again is what the incoming
/// filament's path was left pulled back by: nothing on its first use.
///
/// Only where the change G-code tells the printer the same length
/// (`new_extruder_retracted_length`). A project saved with an older one,
/// which says `retract_length_toolchange` at every change, keeps what that
/// was made for.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Paths {
    of: Vec<usize>,
    /// Per filament, the length and the extra it is changed with in place of
    /// its own: PVA's own are for a hotend that keeps it. In one it shares it
    /// is unloaded at every change, and its shorter restart would be missing
    /// on the next filament (Bambu Studio's
    /// `Extruder::filament_toolchange_override`).
    change: Vec<Option<[f64; 2]>>,
}

impl Paths {
    /// Of the filaments `used` on a plate grouped as `map` has it.
    pub(crate) fn new(all: &[PrintSettings], map: &NozzleMap, used: &[usize]) -> Option<Self> {
        let first = all.first()?;
        let told = (first.change_filament_gcode.as_ref())
            .is_some_and(|code| code.contains("new_extruder_retracted_length"));
        if !told || (map.hotends && !first.single_nozzle) {
            return None;
        }
        let of: Vec<usize> = (0..all.len())
            .map(|filament| match map.hotends {
                true => map.nozzle(filament),
                false => map.extruder(filament),
            })
            .collect();
        let sharing = |path: usize| used.iter().filter(|other| of[**other] == path).count() > 1;
        let change = (all.iter().zip(&of))
            .map(|(own, path)| {
                (own.change_in_shared_hotend).filter(|_| map.hotends && sharing(*path))
            })
            .collect();
        Some(Self { of, change })
    }

    pub(crate) fn of(&self, filament: usize) -> usize {
        self.of.get(filament).copied().unwrap_or(0)
    }

    pub(crate) fn change(&self, filament: usize) -> Option<[f64; 2]> {
        self.change.get(filament).copied().flatten()
    }

    pub(crate) fn count(&self) -> usize {
        self.of.iter().max().map_or(0, |last| last + 1)
    }
}

/// What a change between filaments on a printer of several nozzles keeps
/// track of: the filament each nozzle holds.
#[derive(Clone, Debug, Default)]
pub(crate) struct Held {
    filament: Vec<Option<usize>>,
}

impl Held {
    pub(crate) fn new() -> Self {
        Self {
            filament: vec![None; 2],
        }
    }

    /// The filament now printing is in its nozzle (GCode.cpp
    /// `note_filament_loaded`; on a rack, the nozzle of the extruder's
    /// rack it prints from).
    pub(crate) fn loaded(&mut self, map: &NozzleMap, filament: usize) {
        let nozzle = nozzle_of(map, filament);
        if self.filament.len() <= nozzle {
            self.filament.resize(nozzle + 1, None);
        }
        self.filament[nozzle] = Some(filament);
    }

    /// What a change from `from` to `to` flushes, in mm³, where the two
    /// print from different nozzles (GCode.cpp
    /// `cross_extruder_flush_volume`): what `to`'s nozzle still holds
    /// flushed into it, nothing where it holds nothing or `to` already.
    /// None for a change within one nozzle, which flushes as on a printer
    /// of one nozzle.
    ///
    /// On the H2C's rack this holds for a change onto another nozzle of
    /// the same extruder too: the nozzle taken from the rack still holds
    /// the filament it last printed, which is what the new one pushes out.
    /// As the reference does since aceRage/EdgeSlicer#1160 (measured on
    /// h2c_two_22_pn, two filaments each on a rack nozzle of its own: every
    /// change is `M620.10 ... L0` in both). Owner's decision (2026-11-22): a
    /// rack nozzle is flushed only when it really changes colour. Not
    /// checked on a real H2C or against Bambu Studio.
    pub(crate) fn cross_flush(
        &self,
        map: &NozzleMap,
        from: usize,
        to: usize,
        s: &PrintSettings,
    ) -> Option<f64> {
        let (old, new) = (nozzle_of(map, from), nozzle_of(map, to));
        if old == new {
            return None;
        }
        Some(match self.filament.get(new).copied().flatten() {
            Some(held) if held != to => flush_volume(s, map, held, to),
            _ => 0.0,
        })
    }
}

/// What goes from filament `from` to `to` flushes, in mm³, times the
/// multiplier, on the nozzle `to` prints from. A project with a matrix to
/// each nozzle (2 × n × n, as Bambu Studio writes an H2D project) is read
/// at that nozzle's; one of a single n × n matrix, at it for both.
///
/// As the reference reads it since aceRage/EdgeSlicer#1169
/// (`flush_matrix_layout`).
pub(crate) fn flush_volume(s: &PrintSettings, map: &NozzleMap, from: usize, to: usize) -> f64 {
    let volumes = &s.flush_volumes;
    let filaments = s.filaments.max(1);
    let square = filaments * filaments;
    let (matrix, n) = if volumes.len() == 2 * square {
        let nozzle = map.extruder(to).min(1);
        (&volumes[nozzle * square..(nozzle + 1) * square], filaments)
    } else {
        let n = (volumes.len() as f64).sqrt().round() as usize;
        (&volumes[..], n)
    };
    if from >= n || to >= n {
        return 0.0;
    }
    matrix.get(from * n + to).copied().unwrap_or(0.0)
}

/// The extruder-change long retraction of `filament`, as the change
/// G-code reads it on its `M620.11 K.. R..` line (GCode.cpp
/// `set_ec_retraction_placeholders`): `long_retractions_when_ec` and
/// `retraction_distances_when_ec`, an entry that is `nil` or missing
/// read as off, and no distance with it off.
pub(crate) fn set_ec_retraction(variables: &mut Variables, filament: usize) {
    let entry = |variables: &Variables, name: &str| -> Option<String> {
        let list = variables.list(name)?;
        let value = list.get(filament).or(list.first())?.to_string();
        let value = value.trim().to_owned();
        (value != "nil" && !value.is_empty()).then_some(value)
    };
    let long = entry(variables, "long_retractions_when_ec")
        .is_some_and(|value| value != "0" && value != "false");
    let distance = entry(variables, "retraction_distances_when_ec")
        .and_then(|value| value.parse::<f64>().ok())
        .filter(|value| value.is_finite() && long)
        .unwrap_or(0.0);
    variables.set("long_retraction_when_ec", Value::Bool(long));
    variables.set("retraction_distance_when_ec", Value::Float(distance));
}

/// The long retraction when the filament is cut of `filament`, as the
/// change G-code reads it (GCode.cpp `set_cut_retraction_placeholders`):
/// its `retraction_distances_when_cut`, and `long_retractions_when_cut`
/// where that distance is above 0 (the list is the effective one already,
/// `settings.rs`). Set for the first filament and after each change, so a
/// change G-code reads the outgoing filament's.
pub(crate) fn set_cut_retraction(variables: &mut Variables, filament: usize) {
    let entry = |variables: &Variables, name: &str| -> Option<String> {
        let list = variables.list(name)?;
        Some(
            list.get(filament)
                .or(list.first())?
                .to_string()
                .trim()
                .to_owned(),
        )
    };
    let distance = entry(variables, "retraction_distances_when_cut")
        .and_then(|value| value.parse::<f64>().ok())
        .filter(|value| value.is_finite())
        .unwrap_or(0.0);
    let long = entry(variables, "long_retractions_when_cut")
        .is_some_and(|value| value != "0" && value != "false" && value != "nil")
        && distance > 0.0;
    variables.set("retraction_distance_when_cut", Value::Float(distance));
    variables.set("long_retraction_when_cut", Value::Bool(long));
}

/// The grouping's maps as the file's settings list them, in place of the
/// project's (GCode.cpp `append_full_config`, `grouping_header_maps`):
/// `filament_map`, `filament_nozzle_map` and `filament_volume_map`.
pub(crate) fn listed(plate: &Plate, key: &str) -> Option<String> {
    let map = plate.nozzles.as_ref()?;
    let join = |values: &mut dyn Iterator<Item = String>| values.collect::<Vec<_>>().join(",");
    match key {
        "filament_map" => Some(join(&mut map.extruders.iter().map(u32::to_string))),
        "filament_nozzle_map" => Some(join(&mut map.nozzles.iter().map(i32::to_string))),
        "filament_volume_map" => Some(join(&mut map.volumes.iter().map(i32::to_string))),
        _ => None,
    }
}

/// Whether `key` is one of the idle-nozzle pre-heating settings and the
/// printer pre-heats: the reference lists them in the file's settings only
/// then (GCode.cpp `append_full_config`, `dump_pre_heating_keys`).
pub(crate) fn listed_pre_heating(settings: &edge_config::Settings, key: &str) -> bool {
    const KEYS: [&str; 3] = [
        "enable_pre_heating",
        "filament_pre_cooling_temperature",
        "filament_preheat_temperature_delta",
    ];
    KEYS.contains(&key) && settings.flag("enable_pre_heating").ok().flatten() == Some(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rack_nozzle_is_known_by_its_number_in_the_templates_lists() {
        let extruders = || {
            let mut variables = Variables::default();
            variables.set_list("nozzle_diameter_at_nozzle_id", vec![Value::text("0.4"); 2]);
            variables.set_list("nozzle_volume_types", vec![Value::Int(0), Value::Int(0)]);
            variables
        };
        let texts = |variables: &Variables, name: &str| -> Vec<String> {
            (variables.list(name).unwrap().iter())
                .map(ToString::to_string)
                .collect()
        };
        // The left nozzle, and the right extruder's rack of two sizes and
        // kinds, filaments on nozzles 0, 3 and 1.
        let nozzle = |diameter: &str, kind: &str| (diameter.to_string(), kind.to_string());
        let map = NozzleMap {
            hotends: false,
            extruders: vec![1, 2, 2],
            nozzles: vec![0, 3, 1],
            volumes: vec![0, 0, 3],
            rack: vec![
                nozzle("0.4", "Standard"),
                nozzle("0.4", "TPU High Flow"),
                nozzle("0.6", "Standard"),
                nozzle("0.6", "Standard"),
            ],
        };
        let mut variables = extruders();
        by_nozzle_id(&mut variables, &map);
        assert_eq!(
            texts(&variables, "nozzle_diameter_at_nozzle_id"),
            ["0.4", "0.4", "0.6", "0.6"]
        );
        assert_eq!(
            texts(&variables, "nozzle_volume_types"),
            ["Standard", "TPU High Flow", "Standard", "Standard"]
        );
        // One nozzle to each extruder (the H2D): nothing changes.
        let mut two = extruders();
        let h2d = NozzleMap {
            extruders: vec![1, 2],
            nozzles: vec![0, 1],
            ..NozzleMap::default()
        };
        by_nozzle_id(&mut two, &h2d);
        assert_eq!(texts(&two, "nozzle_diameter_at_nozzle_id"), ["0.4", "0.4"]);
        assert_eq!(texts(&two, "nozzle_volume_types"), ["0", "0"]);
    }

    #[test]
    fn each_extruder_gets_its_own_hotend_rates() {
        // The H2C's shape: the right extruder's own variant comes after the
        // left's two.
        let mut variables = Variables::default();
        let text = |list: &[&str]| {
            list.iter()
                .map(|text| Value::text(*text))
                .collect::<Vec<_>>()
        };
        variables.set_list("printer_extruder_id", text(&["1", "1", "2", "2"]));
        variables.set_list(
            "printer_extruder_variant",
            text(&[
                "Direct Drive Standard",
                "Direct Drive High Flow",
                "Direct Drive Standard",
                "Direct Drive High Flow",
            ]),
        );
        variables.set_list("extruder_type", text(&["Direct Drive", "Direct Drive"]));
        variables.set_list("nozzle_volume_type", text(&["Standard", "High Flow"]));
        variables.set_list("hotend_cooling_rate", text(&["1.8", "1.9", "3.3", "3.4"]));
        variables.set_list("hotend_heating_rate", text(&["2", "2"]));
        hotend_rates(&mut variables, 2);
        let rates: Vec<String> = (variables.list("hotend_cooling_rate").unwrap().iter())
            .map(ToString::to_string)
            .collect();
        assert_eq!(rates, ["1.8", "3.4"]);
        // A list already to each extruder is left as it is.
        assert_eq!(variables.list("hotend_heating_rate").unwrap().len(), 2);
    }
}
