//! The nozzles of a nozzle rack (the Bambu Lab H2C's right extruder: six
//! hotends it swaps between), as the project, the printer or the machine
//! sets them, and the sizes filaments are pinned to (ToolSlots.cpp, the
//! reference's "rack nozzle diameters", P4 and P9).
//!
//! - A rack is a text of nozzles, "0.4,0.4,0.6:high_flow", per extruder:
//!   the project's (`extruder_rack_nozzle_override`) over the printer's
//!   (`extruder_rack_nozzle_diameter`) over the machine's own
//!   ([`default_text`]: `extruder_max_nozzle_count` nozzles of the
//!   extruder's size and kind).
//! - A filament may be pinned to a size of its extruder's rack
//!   (`filament_rack_nozzle_diameter`) or to one of its slots
//!   (`filament_rack_nozzle_slot`, from 1). It prints with that size (its
//!   walls and fill are laid for it, `crate::nozzle_process`) and on a
//!   nozzle of it: the grouping is moved onto such nozzles ([`pin`]) and
//!   checked ([`check`]).
//!
//! - The places of a rack may be of several kinds, "0.4,0.4:high_flow" (a
//!   Hybrid extruder, `nozzle_volume_type`, names them so or counts them in
//!   `extruder_nozzle_stats`). A filament prints at the flow of the place it
//!   is grouped onto (`crate::by_flow`): the High Flow values of the process
//!   and the filament on a High Flow place, the Standard ones elsewhere; it
//!   may be kept to the places of one kind ([`kind_pin`]). On purpose not
//!   the pinned reference, which groups onto such places and then prints
//!   every filament of the extruder at the extruder's own flow
//!   (BambuFlowSupport.cpp `filament_volume_types_from_map` reads
//!   `nozzle_volume_type` alone): three Standard places in the rack of a
//!   High Flow extruder are told to lay outer walls at 500 mm/s, and a High
//!   Flow place in a Standard one's never prints faster than a Standard one.
//!
//! What is refused here, each with what to do: a rack text on an extruder
//! that holds fewer nozzles (the reference takes the text as it is), a
//! filament on a place of a kind the extruder has no values for
//! ([`closed`]) and a pin no extruder can take on an automatic filament map
//! ([`check_automatic`]).
//!
//! Filaments of one plate may print from rack nozzles of two sizes, each with
//! the process of its own (`crate::nozzle_process`), what a larger nozzle
//! lays taking several layers together (`crate::slabs`) and, on a printer of
//! one extruder, the prime tower too. The reference's warnings come with it
//! ([`untried`], [`two_sizes_on_one_rack`]).
//!
//! Two rules are the reference's since aceRage/EdgeSlicer#1163:
//! filaments pinned to a size spread over free nozzles of it ([`pin`],
//! rule S), and a pin is honoured on an automatic filament map
//! ([`settle_automatic`], [`pin_bars`], rules P and P2: filaments of
//! another size kept off a rack its pins put on one size). With the
//! review changes R1-R4 there (aceRage/EdgeSlicer#1163's review): the
//! result on an automatic map does not depend on the saved map (FORCED
//! and FREE pins, [`pin_extruders`], [`pin_bars`]); a map moved printing
//! object by object is checked for reach (`crate::grouping`); "Nozzle
//! Manual" is a map set by hand ([`hand_set`]); and a pin its hand-set
//! extruder cannot take is refused ([`validate`]).

use edge_config::Settings;
use edge_group::{GroupResult, NozzleInfo, VolumeType};

use crate::Failure;
use crate::warnings::Warning;

/// Two diameters are one size (ToolSlots.cpp `same_nozzle_diameter`).
pub(crate) fn same(a: f64, b: f64) -> bool {
    (a - b).abs() < 0.001
}

/// One nozzle of a rack text: its diameter and, where the text says
/// ":<kind>", its kind.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct RackNozzle {
    pub diameter: f64,
    pub kind: VolumeType,
    pub kind_given: bool,
}

/// ToolSlots.cpp `parse_nozzle_volume`.
fn kind_word(word: &str) -> Option<VolumeType> {
    let word = word.trim().to_lowercase().replace(' ', "_");
    Some(match word.as_str() {
        "standard" | "std" => VolumeType::STANDARD,
        "high_flow" | "hf" => VolumeType::HIGH_FLOW,
        "tpu_high_flow" => VolumeType::TPU_HIGH_FLOW,
        "tpu285" => VolumeType::TPU_285,
        "e3d_high_flow" => VolumeType::E3D_HIGH_FLOW,
        _ => return None,
    })
}

/// A kind's word in a rack text (`nozzle_volume_word`).
fn word_of(kind: VolumeType) -> &'static str {
    match kind {
        VolumeType::HIGH_FLOW => "high_flow",
        VolumeType::HYBRID => "hybrid",
        VolumeType::TPU_HIGH_FLOW => "tpu_high_flow",
        VolumeType::TPU_285 => "tpu285",
        VolumeType::E3D_HIGH_FLOW => "e3d_high_flow",
        _ => "standard",
    }
}

/// The reference's `parse_positive_number`: the whole word a number above 0.
fn positive(word: &str) -> Option<f64> {
    word.trim()
        .parse::<f64>()
        .ok()
        .filter(|value| value.is_finite() && *value > 0.0)
}

/// ToolSlots.cpp `parse_rack_nozzles`: the nozzles of a rack text, entries
/// that are not a positive number skipped; a kind it cannot read is
/// Standard and not given, as there.
pub(crate) fn parse(text: &str) -> Vec<RackNozzle> {
    text.split(',')
        .filter_map(|entry| {
            let entry = entry.trim();
            let (size, kind) = match entry.split_once(':') {
                Some((size, kind)) => (size, Some(kind)),
                None => (entry, None),
            };
            let diameter = positive(size)?;
            let kind = kind.and_then(kind_word);
            Some(RackNozzle {
                diameter,
                kind: kind.unwrap_or(VolumeType::STANDARD),
                kind_given: kind.is_some(),
            })
        })
        .collect()
}

fn numbers(settings: &Settings, key: &str) -> Vec<f64> {
    (settings.floats(key).ok().flatten().unwrap_or_default())
        .into_iter()
        .map(|value| value.unwrap_or(0.0))
        .collect()
}

/// How many nozzles each extruder holds (`extruder_max_nozzle_count`, at
/// least one).
pub(crate) fn counts(settings: &Settings) -> Vec<i32> {
    numbers(settings, "extruder_max_nozzle_count")
        .into_iter()
        .map(|count| (count as i32).max(1))
        .collect()
}

/// Refuses, on a printer whose rack hotends count as extruders
/// (`Settings::hotends_as_extruders`: the H3C and P3C), for the plate's
/// filaments by number: one of 2.85 mm where the rack has no nozzle for it
/// (a TPU285 one), and several filaments on
/// a nozzle they are not grouped for, whose hotends would be unknown.
pub(crate) fn hotends_followed(settings: &Settings, used: &[usize]) -> Result<(), Failure> {
    if !settings.hotends_as_extruders()? {
        return Ok(());
    }
    let diameters = settings.floats("filament_diameter")?.unwrap_or_default();
    let thick = (used.iter()).find(|filament| {
        (diameters.get(*filament - 1).copied().flatten()).is_some_and(|diameter| diameter > 2.5)
    });
    let fits = |rack: &Vec<RackNozzle>| (rack.iter()).any(|at| at.kind == VolumeType::TPU_285);
    if let Some(filament) = thick
        && !racks(settings).iter().any(fits)
    {
        return Err(format!(
            "Filament {filament} is 2.85 mm thick and prints from a TPU285 nozzle only: set one of \
             the rack's nozzles to TPU285. (extruder_rack_nozzle_override); no G-code was written"
        )
        .into());
    }
    if used.len() > 1 && !crate::pipeline::groups_onto_nozzles(settings) {
        return Err(
            "extruder_variant_list: a print in several filaments with one kind of nozzle listed on \
             a printer whose rack hotends count as extruders (H3C, P3C) is not done yet; no G-code \
             was written"
                .into(),
        );
    }
    Ok(())
}

/// An extruder's kind of nozzle (`nozzle_volume_type`, Standard where the
/// list has no entry).
fn extruder_kind(settings: &Settings, extruder: usize) -> VolumeType {
    (settings.texts("nozzle_volume_type"))
        .and_then(|kinds| kinds.get(extruder))
        .and_then(|name| VolumeType::from_name(name.trim()))
        .unwrap_or(VolumeType::STANDARD)
}

/// A diameter as the reference writes it in a rack text and in messages
/// (`format_nozzle_diameter_word`, `format_diameter_to_str`): "0.4", "0.25".
pub(crate) fn size_text(diameter: f64) -> String {
    let text = format!("{diameter:.2}");
    let text = text.trim_end_matches('0');
    text.trim_end_matches('.').to_owned()
}

/// ToolSlots.cpp `default_rack_nozzle_text`: the rack an extruder has when
/// neither the project nor the printer names one, `extruder_max_nozzle_count`
/// nozzles of its size; none for an extruder without a rack or a Hybrid
/// one. A `default_nozzle_volume_type` as long as all slots of all extruders
/// gives one kind per slot (the H3C's slot 8, "TPU285"); a shorter one gives
/// one per extruder, which the extruder's own kind says already.
pub(crate) fn default_text(settings: &Settings, extruder: usize) -> String {
    let counts = counts(settings);
    let Some(&count) = counts.get(extruder).filter(|count| **count >= 2) else {
        return String::new();
    };
    if extruder_kind(settings, extruder) == VolumeType::HYBRID {
        return String::new();
    }
    let Some(&size) = numbers(settings, "nozzle_diameter")
        .get(extruder)
        .filter(|size| **size > 0.0)
    else {
        return String::new();
    };
    let total: i32 = counts.iter().sum();
    let first: i32 = counts[..extruder].iter().sum();
    let slots = (settings.texts("default_nozzle_volume_type"))
        .filter(|kinds| kinds.len() == total as usize && kinds.len() > counts.len())
        .map_or(&[][..], |kinds| {
            &kinds[first as usize..(first + count) as usize]
        });
    (0..count as usize)
        .map(|slot| {
            let kind = (slots.get(slot)).and_then(|name| VolumeType::from_name(name.trim()));
            match kind {
                Some(kind) if kind != VolumeType::STANDARD && kind != VolumeType::HYBRID => {
                    format!("{}:{}", size_text(size), word_of(kind))
                }
                _ => size_text(size),
            }
        })
        .collect::<Vec<_>>()
        .join(",")
}

/// An extruder's rack text (ToolSlots.cpp `rack_text_of`), and the key it
/// came from (none for the machine's own).
pub(crate) fn text_of(settings: &Settings, extruder: usize) -> (String, Option<&'static str>) {
    for key in [
        "extruder_rack_nozzle_override",
        "extruder_rack_nozzle_diameter",
    ] {
        if let Some(text) = (settings.texts(key))
            .and_then(|texts| texts.get(extruder))
            .filter(|text| !text.trim().is_empty())
        {
            return (text.clone(), Some(key));
        }
    }
    if let Some(text) = counted_text(settings, extruder) {
        return (text, Some("extruder_nozzle_stats"));
    }
    (default_text(settings, extruder), None)
}

/// The rack of a Hybrid extruder nobody has listed the places of, from how
/// many nozzles of each kind it holds (`extruder_nozzle_stats`,
/// "Standard#3|High Flow#3"), in the order of the kinds
/// (MultiNozzleUtils.cpp `build_nozzle_list`).
fn counted_text(settings: &Settings, extruder: usize) -> Option<String> {
    let several = counts(settings)
        .get(extruder)
        .is_some_and(|holds| *holds > 1);
    if !several || extruder_kind(settings, extruder) != VolumeType::HYBRID {
        return None;
    }
    let size = numbers(settings, "nozzle_diameter")
        .get(extruder)
        .copied()?;
    let mut held: Vec<(VolumeType, usize)> = (settings.texts("extruder_nozzle_stats")?)
        .get(extruder)?
        .split('|')
        .filter_map(|entry| {
            let (kind, count) = entry.split_once('#')?;
            Some((
                VolumeType::from_name(kind.trim())?,
                count.trim().parse().ok()?,
            ))
        })
        .collect();
    held.sort();
    let places: Vec<String> = (held.iter())
        .flat_map(|(kind, count)| std::iter::repeat_n(*kind, (*count).min(64)))
        .map(|kind| match kind {
            VolumeType::STANDARD => size_text(size),
            _ => format!("{}:{}", size_text(size), word_of(kind)),
        })
        .collect();
    (!places.is_empty()).then(|| places.join(","))
}

/// Each extruder's rack (ToolSlots.cpp `extruder_rack_nozzles`): empty for
/// one without; a nozzle whose kind the text does not give is of the
/// extruder's kind (Standard for a Hybrid one).
pub(crate) fn racks(settings: &Settings) -> Vec<Vec<RackNozzle>> {
    let extruders = numbers(settings, "nozzle_diameter").len();
    (0..extruders)
        .map(|extruder| {
            let mut kind = extruder_kind(settings, extruder);
            if kind == VolumeType::HYBRID {
                kind = VolumeType::STANDARD;
            }
            let mut rack = parse(&text_of(settings, extruder).0);
            for nozzle in &mut rack {
                if !nozzle.kind_given {
                    nozzle.kind = kind;
                }
            }
            rack
        })
        .collect()
}

/// A nozzle in a rack: its size in mm and its kind by the setting's name.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RackPlace {
    pub size: f64,
    pub kind: &'static str,
}

/// What each extruder's rack holds, in the order of its slots, under a
/// project's settings; empty for an extruder that holds one nozzle.
pub fn rack_places(settings: &Settings) -> Vec<Vec<RackPlace>> {
    let counts = counts(settings);
    (racks(settings).into_iter().enumerate())
        .map(|(extruder, rack)| {
            if counts.get(extruder).is_none_or(|count| *count < 2) {
                return Vec::new();
            }
            (rack.iter())
                .map(|nozzle| RackPlace {
                    size: nozzle.diameter,
                    kind: nozzle.kind.name(),
                })
                .collect()
        })
        .collect()
}

/// The text of a rack that holds these, on an extruder of kind `own`
/// (ToolSlots.cpp `format_rack_nozzles`): a place of another kind has its
/// word, "0.4,0.4:tpu285".
pub fn rack_text(places: &[RackPlace], own: &str) -> String {
    let text = |place: &RackPlace| {
        let size = size_text(place.size);
        match VolumeType::from_name(place.kind) {
            Some(kind) if place.kind != own => format!("{size}:{}", word_of(kind)),
            _ => size,
        }
    };
    places.iter().map(text).collect::<Vec<_>>().join(",")
}

/// A place of a rack as a text names it, "0.4" or "0.4:tpu285"; one without
/// a kind is of kind `own`.
pub fn rack_place(text: &str, own: &'static str) -> Option<RackPlace> {
    let [nozzle] = parse(text)[..] else {
        return None;
    };
    Some(RackPlace {
        size: nozzle.diameter,
        kind: match nozzle.kind_given {
            true => nozzle.kind.name(),
            false => own,
        },
    })
}

/// The kinds of nozzle for 1.75 mm filament a rack of `extruder` (from 0)
/// takes, by the setting's names; Standard where the printer names none.
pub fn rack_kinds(settings: &Settings, extruder: usize) -> Vec<&'static str> {
    let mut kinds: Vec<&str> = (kinds_taken(settings, extruder).into_iter())
        .filter(|kind| ![VolumeType::TPU_285, VolumeType::TPU_HIGH_FLOW].contains(kind))
        .map(VolumeType::name)
        .collect();
    if kinds.is_empty() {
        kinds.push(VolumeType::STANDARD.name());
    }
    kinds
}

/// Whether the printer has a place for 2.85 mm filament (the H3C's eighth,
/// `default_nozzle_volume_type` "TPU285").
pub fn has_thick_places(settings: &Settings) -> bool {
    (settings.texts("default_nozzle_volume_type")).is_some_and(|kinds| {
        (kinds.iter()).any(|kind| VolumeType::from_name(kind.trim()) == Some(VolumeType::TPU_285))
    })
}

/// Whether the printer can have a nozzle for 2.85 mm filament
/// (`printer_has_tpu285_path`): the P3C's presets have settings for it,
/// though its rack comes without one.
fn takes_thick(settings: &Settings, mut kinds: impl Iterator<Item = VolumeType>) -> bool {
    let listed = ["extruder_variant_list", "printer_extruder_variant"];
    has_thick_places(settings)
        || kinds.any(|kind| kind == VolumeType::TPU_285)
        || (listed
            .iter()
            .filter_map(|key| settings.texts(key))
            .flatten())
        .any(|kinds| kinds.contains(VolumeType::TPU_285.name()))
}

/// Whether `filament` (from 0) fits a nozzle of `kind`, by its thickness
/// (`nozzle_type_fits_filament`).
fn fits(settings: &Settings, result: &GroupResult, kind: VolumeType, filament: usize) -> bool {
    let diameter = (numbers(settings, "filament_diameter")
        .get(filament)
        .copied())
    .unwrap_or(0.0);
    diameter <= 0.0
        || (diameter > 2.5) == (kind == VolumeType::TPU_285)
        || !takes_thick(
            settings,
            result.nozzles.iter().map(|nozzle| nozzle.volume_type),
        )
}

/// Refuses a filament that came to print on a nozzle it does not fit, on a
/// printer with a nozzle for 2.85 mm filament: that takes no other, and no
/// other takes that (ToolSlots.cpp `check_rack_nozzle_diameters`,
/// aceRage/EdgeSlicer#1754).
pub(crate) fn check_thick(settings: &Settings, result: &GroupResult) -> Result<(), Failure> {
    let diameters = numbers(settings, "filament_diameter");
    for filament in &result.used {
        let diameter = diameters.get(*filament as usize).copied().unwrap_or(0.0);
        let Some(nozzle) = result.nozzle_for(i64::from(*filament)) else {
            continue;
        };
        if !fits(settings, result, nozzle.volume_type, *filament as usize) {
            return Err(format!(
                "The {} nozzle can not print filament {} ({} mm). (filament_rack_nozzle_slot); \
                 no G-code was written",
                nozzle.volume_type.name(),
                filament + 1,
                size_text(diameter)
            )
            .into());
        }
    }
    Ok(())
}

/// The one kind of nozzle `filament` (from 0) is to print from, where it is
/// kept to one: its entry of `filament_volume_map`, a kind by its number (2,
/// Hybrid, for any). A filament set to a place of the rack takes the kind of
/// that place.
///
/// The reference reads the list on a map set by hand alone
/// (ToolOrdering.cpp `build_filament_group_context`). Two things differ:
/// - The setting's default, one 0, says nothing here. There it keeps the
///   first filament, and only that, to Standard nozzles.
/// - On an automatic map a list that says 2 of some filament counts too: it
///   was made by hand, since the list a grouping leaves behind names every
///   filament's nozzle. (A list for all filaments made by hand has a 2 after
///   the last; the reference cuts it to the filaments.)
pub(crate) fn kind_pin(settings: &Settings, filament: usize) -> Option<VolumeType> {
    let several =
        (racks(settings).iter()).any(|rack| rack.iter().any(|nozzle| nozzle.kind != rack[0].kind));
    kept_kind(settings, filament).filter(|_| several && slot_pin(settings, filament) == 0)
}

/// [`kind_pin`], whatever the racks hold.
pub(crate) fn kept_kind(settings: &Settings, filament: usize) -> Option<VolumeType> {
    let list: Vec<i32> = (settings.texts("filament_volume_map")?.iter())
        .map(|kind| kind.trim().parse().unwrap_or(VolumeType::HYBRID.0))
        .collect();
    let unset = list == [VolumeType::STANDARD.0];
    if unset || (automatic(settings) && !list.contains(&VolumeType::HYBRID.0)) {
        return None;
    }
    Some(VolumeType(*list.get(filament)?)).filter(|kind| *kind != VolumeType::HYBRID)
}

/// Refuses a grouping that put a filament on a nozzle of another kind than
/// it is kept to ([`kind_pin`]): no nozzle of it was left for it. And one
/// that put it on a nozzle there are no values for ([`closed`]), where it
/// is set to that place.
pub(crate) fn check_kinds(settings: &Settings, result: &GroupResult) -> Result<(), Failure> {
    let counts = counts(settings);
    for filament in &result.used {
        if let Some(nozzle) = result.nozzle_for(i64::from(*filament)) {
            let extruder = nozzle.extruder_id.max(0) as usize;
            if counts.get(extruder).is_some_and(|holds| *holds > 1)
                && closed(settings, extruder, nozzle.volume_type)
            {
                return Err(format!(
                    "Filament {} would print from a {} nozzle, which the printer's presets have \
                     no settings for (extruder_variant_list). Set it to another nozzle of the \
                     rack. (filament_rack_nozzle_slot); no G-code was written",
                    filament + 1,
                    nozzle.volume_type.name()
                )
                .into());
            }
        }
        let Some(kind) = kind_pin(settings, *filament as usize) else {
            continue;
        };
        let nozzle = result.nozzle_for(i64::from(*filament));
        if nozzle.is_some_and(|nozzle| nozzle.volume_type != kind) {
            return Err(format!(
                "Filament {} is set to print from a {} nozzle, but there is none it can print \
                 from here. Set it to another, or change the rack. (filament_volume_map); no \
                 G-code was written",
                filament + 1,
                kind.name()
            )
            .into());
        }
    }
    Ok(())
}

/// Whether each nozzle prints at High Flow, extruder by extruder: a rack's
/// places (one for 2.85 mm filament does not), else the extruder's own.
pub(crate) fn flows(settings: &Settings) -> Vec<Vec<bool>> {
    let high = |kind: VolumeType| crate::nozzle_set::is_high_flow(kind.name());
    (racks(settings).iter().enumerate())
        .map(|(extruder, rack)| {
            let places: Vec<bool> = (rack.iter()).map(|nozzle| high(nozzle.kind)).collect();
            match places.is_empty() {
                true => vec![high(extruder_kind(settings, extruder))],
                false => places,
            }
        })
        .collect()
}

/// Whether some rack holds nozzles of more than one size
/// (`has_mixed_rack_diameters`).
pub(crate) fn mixed_sizes(racks: &[Vec<RackNozzle>]) -> bool {
    racks
        .iter()
        .any(|rack| rack.iter().any(|n| !same(n.diameter, rack[0].diameter)))
}

/// Whether, on a printer of one extruder, some filament is set to a rack
/// nozzle of another size than the extruder's.
pub(crate) fn of_another_size(settings: &Settings) -> bool {
    let nozzles = numbers(settings, "nozzle_diameter");
    let [own] = nozzles[..] else {
        return false;
    };
    let racks = racks(settings);
    let filaments = settings.texts("filament_diameter").map_or(0, <[_]>::len);
    mixed_sizes(&racks)
        && (0..filaments).any(|filament| !same(filament_size(settings, &racks, filament), own))
}

/// Each filament's extruder, from 0, by `filament_map` (`crate::nozzle_process::extruders_of`;
/// the reference's `physical_extruder_for_filament`, see there for an
/// automatic map).
fn extruder_of(settings: &Settings, filament: usize) -> usize {
    let extruders = numbers(settings, "nozzle_diameter").len().max(1);
    crate::nozzle_process::extruders_of(settings, extruders)
        .get(filament)
        .copied()
        .unwrap_or(0)
}

/// Whether the printer has a nozzle rack (`printer_has_nozzle_rack`): one
/// that does not say how many nozzles it holds has one where it lists them.
fn has_rack(settings: &Settings) -> bool {
    if settings.texts("extruder_max_nozzle_count").is_some() {
        return counts(settings).iter().any(|holds| *holds > 1);
    }
    let extruders = numbers(settings, "nozzle_diameter").len();
    (0..extruders).any(|extruder| !text_of(settings, extruder).0.trim().is_empty())
}

/// The rack size each filament is set to, 0 for none; nothing on a printer
/// without a rack, which a size kept from another printer does nothing on
/// (`filament_rack_size_in_effect`, aceRage/EdgeSlicer#1789).
fn sizes_set(settings: &Settings) -> Vec<f64> {
    let listed = (settings.texts("extruder_rack_nozzle_diameter"))
        .is_some_and(|racks| racks.iter().any(|text| !text.trim().is_empty()));
    match listed || has_rack(settings) {
        true => numbers(settings, "filament_rack_nozzle_diameter"),
        false => Vec::new(),
    }
}

/// The slot `filament` (from 0) is pinned to, from 1; 0 for none, and on a
/// printer without a rack (`filament_rack_slot_in_effect`).
pub(crate) fn slot_pin(settings: &Settings, filament: usize) -> usize {
    (settings
        .texts("filament_rack_nozzle_slot")
        .filter(|_| has_rack(settings)))
    .and_then(|pins| pins.get(filament))
    .and_then(|pin| pin.trim().parse::<i64>().ok())
    .map_or(0, |pin| pin.max(0) as usize)
}

/// Whether some filament is pinned to a slot (`has_filament_rack_slot_pins`).
pub(crate) fn has_slot_pins(settings: &Settings) -> bool {
    let count = settings
        .texts("filament_rack_nozzle_slot")
        .map_or(0, <[String]>::len);
    (0..count).any(|filament| slot_pin(settings, filament) > 0)
}

/// The rack size `filament` (from 0) is pinned to, 0 for none
/// (`filament_rack_pin`): its slot's size, else `filament_rack_nozzle_diameter`.
pub(crate) fn size_pin(settings: &Settings, racks: &[Vec<RackNozzle>], filament: usize) -> f64 {
    let slot = slot_pin(settings, filament);
    if slot > 0
        && let Some(nozzle) = racks
            .get(extruder_of(settings, filament))
            .and_then(|rack| rack.get(slot - 1))
    {
        return nozzle.diameter;
    }
    sizes_set(settings)
        .get(filament)
        .copied()
        .filter(|pin| *pin > 0.0)
        .unwrap_or(0.0)
}

/// Whether some filament is pinned to a size or a slot, on a printer without
/// a rack too, where the pin is kept and does nothing.
pub(crate) fn any_pins_kept(settings: &Settings) -> bool {
    ["filament_rack_nozzle_slot", "filament_rack_nozzle_diameter"]
        .iter()
        .any(|key| numbers(settings, key).iter().any(|pin| *pin > 0.0))
}

/// Whether one of the filaments `used` (from 0) is pinned.
pub(crate) fn any_pins_of(settings: &Settings, used: &[u32]) -> bool {
    let sizes = sizes_set(settings);
    (used.iter().map(|filament| *filament as usize)).any(|filament| {
        slot_pin(settings, filament) > 0 || sizes.get(filament).is_some_and(|pin| *pin > 0.0)
    })
}

/// The filaments (from 0) whose pin only one extruder can take
/// (`tied_to_rack_nozzle`).
pub(crate) fn tied(settings: &Settings) -> std::collections::BTreeSet<usize> {
    let racks = racks(settings);
    let filaments = settings
        .texts("filament_diameter")
        .map_or(0, <[String]>::len);
    let one = |filament: &usize| {
        pin_extruders(settings, &racks, *filament).is_some_and(|can| can.len() == 1)
    };
    match racks.iter().all(Vec::is_empty) {
        true => Default::default(),
        false => (0..filaments).filter(one).collect(),
    }
}

/// The size of nozzle `filament` (from 0) prints with
/// (`nozzle_diameter_for_filament`): its extruder's, or the rack size it is
/// pinned to where its extruder's rack has one.
pub(crate) fn filament_size(
    settings: &Settings,
    racks: &[Vec<RackNozzle>],
    filament: usize,
) -> f64 {
    let nozzles = numbers(settings, "nozzle_diameter");
    let Some(last) = nozzles.len().checked_sub(1) else {
        return 0.0;
    };
    let extruder = extruder_of(settings, filament).min(last);
    let own = nozzles[extruder];
    let rack = racks.get(extruder).map_or(&[][..], Vec::as_slice);
    let pin = size_pin(settings, racks, filament);
    if rack.is_empty() || pin <= 0.0 {
        return own;
    }
    rack.iter()
        .find(|nozzle| same(nozzle.diameter, pin))
        .map_or(own, |nozzle| nozzle.diameter)
}

/// The layer heights a printer lays, and the rack nozzle they are of when
/// it is one of another size than its extruder carries.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HeightLimits {
    pub least: f64,
    pub most: f64,
    /// The rack nozzle's size and its filament, by number from 1.
    pub rack: Option<(f64, usize)>,
}

/// The layer heights the filaments `used` (from 1) can be laid at with
/// these settings: the limits of the printer's extruders; where those are
/// of different sizes, of the finest one that prints; and the window of a
/// rack nozzle, when that is the finest and its extruder's limits are not
/// of its size (NozzleProcess.cpp `layer_height_limits_for_nozzles`,
/// AdaptiveLayerMerge.cpp `rack_nozzle_layer_height_limits`). None where
/// the printer names no limits.
pub fn height_limits(settings: &Settings, used: &[usize]) -> Option<HeightLimits> {
    let (mins, maxs) = (
        numbers(settings, "min_layer_height"),
        numbers(settings, "max_layer_height"),
    );
    let mut limits = HeightLimits {
        least: mins.iter().copied().reduce(f64::min)?,
        most: maxs.iter().copied().reduce(f64::max)?,
        rack: None,
    };
    let nozzles = numbers(settings, "nozzle_diameter");
    let racks = racks(settings);
    // The first of the finest: its size, its filament and its extruder.
    let finest = (used.iter())
        .filter_map(|filament| {
            let at = filament.checked_sub(1)?;
            let size = filament_size(settings, &racks, at);
            (size > 0.0).then(|| (size, *filament, extruder_of(settings, at)))
        })
        .reduce(
            |finest, next| match next.0 < finest.0 && !same(next.0, finest.0) {
                true => next,
                false => finest,
            },
        );
    let Some((size, filament, extruder)) = finest else {
        return Some(limits);
    };
    let of = |values: &[f64]| values.get(extruder).or(values.first()).copied();
    if nozzles.get(extruder).is_some_and(|own| !same(*own, size)) {
        (limits.least, limits.most) = crate::nozzle_process::nozzle_range(size);
        limits.rack = Some((size, filament));
    } else if nozzles.iter().any(|own| !same(*own, nozzles[0]))
        && let (Some(least), Some(most)) = (of(&mins), of(&maxs))
    {
        (limits.least, limits.most) = (least, most);
    }
    Some(limits)
}

/// "Left", "Right" on Bambu's two-extruder printers, else "T2"
/// (`rack_slot_name`'s side).
fn side_name(extruders: usize, extruder: usize) -> String {
    if extruders == 2 {
        if extruder == 0 {
            "Left".to_owned()
        } else {
            "Right".to_owned()
        }
    } else {
        format!("T{}", extruder + 1)
    }
}

/// "Right slot 3" (`rack_slot_name` on Bambu's two-extruder printers).
fn slot_name(extruders: usize, extruder: usize, slot: usize) -> String {
    format!("{} slot {slot}", side_name(extruders, extruder))
}

/// The kinds of nozzle an extruder takes, by its printer's
/// `extruder_variant_list` ("Direct Drive Standard,Direct Drive High Flow").
pub(crate) fn kinds_taken(settings: &Settings, extruder: usize) -> Vec<VolumeType> {
    (settings.texts("extruder_variant_list"))
        .and_then(|lists| lists.get(extruder))
        .map_or("", String::as_str)
        .split(',')
        .filter_map(|variant| {
            let variant = variant.trim();
            let kind = (variant.strip_prefix("Direct Drive "))
                .or_else(|| variant.strip_prefix("Bowden "))?;
            VolumeType::from_name(kind)
        })
        .collect()
}

/// Whether nothing is printed from a nozzle of `kind` in `extruder`'s rack:
/// the extruder's presets have no values for that kind
/// (`extruder_variant_list`; an H2C's name none for a TPU High Flow
/// nozzle). The rack may hold one, as the printer reports it; the filaments
/// go to the others. The reference groups onto it and prints at Standard
/// values. A place for 2.85 mm filament is kept to that ([`check_thick`]).
pub(crate) fn closed(settings: &Settings, extruder: usize, kind: VolumeType) -> bool {
    kind != extruder_kind(settings, extruder)
        && kind != VolumeType::TPU_285
        && !kinds_taken(settings, extruder).contains(&kind)
}

/// ToolSlots.cpp `validate_rack_nozzle_diameters`, which Print::validate
/// refuses a slice with (Print.cpp l.3442), and what this engine refuses
/// besides: a rack text of more nozzles than its extruder holds, and one of
/// nothing but nozzles it has no values for ([`closed`]).
/// `used` are the filaments the plate prints, from 0.
pub(crate) fn validate(settings: &Settings, used: &[u32]) -> Result<(), Failure> {
    let racks = racks(settings);
    let nozzles = numbers(settings, "nozzle_diameter");
    let counts = counts(settings);
    for (extruder, rack) in racks.iter().enumerate() {
        if rack.is_empty() {
            continue;
        }
        let (_, key) = text_of(settings, extruder);
        let key = key.unwrap_or("extruder_max_nozzle_count");
        let holds = counts.get(extruder).copied().unwrap_or(1) as usize;
        if rack.len() > holds {
            return Err(format!(
                "{key}: extruder {}'s rack lists {} nozzles, but it holds {holds} \
                 (extruder_max_nozzle_count); list at most {holds}; no G-code was written",
                extruder + 1,
                rack.len()
            )
            .into());
        }
        let open: Vec<&RackNozzle> = (rack.iter())
            .filter(|nozzle| !closed(settings, extruder, nozzle.kind))
            .collect();
        if open.is_empty() {
            return Err(format!(
                "{key}: extruder {}'s rack holds {} nozzles alone, which that extruder has no \
                 settings for (extruder_variant_list); no G-code was written",
                extruder + 1,
                rack[0].kind.name()
            )
            .into());
        }
        let own = nozzles.get(extruder).copied().unwrap_or(0.0);
        if !open.iter().any(|nozzle| same(nozzle.diameter, own)) {
            return Err(format!(
                "Extruder {}: its nozzle diameter {} mm is not one of its rack nozzle \
                 diameters. ({key}); no G-code was written",
                extruder + 1,
                size_text(own)
            )
            .into());
        }
    }
    for filament in used {
        let filament = *filament as usize;
        let pin = size_pin(settings, &racks, filament);
        if pin <= 0.0 {
            continue;
        }
        let extruder = extruder_of(settings, filament);
        let Some(rack) = racks.get(extruder).filter(|rack| !rack.is_empty()) else {
            // Review change R4: a size pin on an extruder without a rack
            // whose own nozzle is of another size is refused, never sliced
            // at the extruder's size without a word (the reference since
            // aceRage/EdgeSlicer#1163).
            let own = nozzles.get(extruder).copied().unwrap_or(0.0);
            if slot_pin(settings, filament) == 0 && !same(own, pin) {
                return Err(format!(
                    "Filament {} asks for a {} mm rack nozzle, but the {} extruder has none. \
                     (filament_rack_nozzle_diameter); no G-code was written",
                    filament + 1,
                    size_text(pin),
                    side_name(racks.len(), extruder)
                )
                .into());
            }
            continue;
        };
        if !rack.iter().any(|nozzle| same(nozzle.diameter, pin)) {
            return Err(format!(
                "Filament {} asks for a {} mm rack nozzle, but extruder {}'s rack has none. \
                 (filament_rack_nozzle_diameter); no G-code was written",
                filament + 1,
                size_text(pin),
                extruder + 1
            )
            .into());
        }
    }
    for filament in used {
        let filament = *filament as usize;
        let slot = slot_pin(settings, filament);
        if slot == 0 {
            continue;
        }
        let extruder = extruder_of(settings, filament);
        let holds = racks.get(extruder).map_or(0, Vec::len);
        if slot > holds {
            return Err(format!(
                "Filament {} is set to print on {}, but that rack has {holds} nozzles. \
                 (filament_rack_nozzle_slot); no G-code was written",
                filament + 1,
                slot_name(racks.len(), extruder, slot)
            )
            .into());
        }
    }
    Ok(())
}

/// Whether `extruder` shows rack slot `slot` (from 1): it holds more than
/// one nozzle and its rack lists at least two and at least `slot`
/// (ToolSlots.cpp `rack_slot_count`).
fn has_slot(settings: &Settings, racks: &[Vec<RackNozzle>], extruder: usize, slot: usize) -> bool {
    let holds = counts(settings).get(extruder).copied().unwrap_or(1);
    let listed = racks.get(extruder).map_or(0, Vec::len);
    holds > 1 && listed >= 2 && listed >= slot
}

/// The extruders (from 0) that can take a pinned filament's pin, none
/// where it is not pinned (work/cppfix/pin/RULE.md, "Which extruders can
/// take a pin", with review change R2): for a slot pin, the lowest
/// extruder that shows that slot (the saved map plays no part); for a size
/// pin, every extruder with a nozzle of that size (in its rack, or its own
/// nozzle where it has no rack). One extruder: the pin is FORCED; two or
/// more: FREE.
pub(crate) fn pin_extruders(
    settings: &Settings,
    racks: &[Vec<RackNozzle>],
    filament: usize,
) -> Option<Vec<usize>> {
    let nozzles = numbers(settings, "nozzle_diameter");
    let slot = slot_pin(settings, filament);
    if slot > 0 {
        let owner = (0..nozzles.len()).find(|e| has_slot(settings, racks, *e, slot));
        return Some(owner.into_iter().collect());
    }
    let size = sizes_set(settings)
        .get(filament)
        .copied()
        .filter(|pin| *pin > 0.0)?;
    Some(
        (0..nozzles.len())
            .filter(|e| match racks.get(*e).filter(|rack| !rack.is_empty()) {
                Some(rack) => rack.iter().any(|nozzle| same(nozzle.diameter, size)),
                None => same(nozzles[*e], size),
            })
            .collect(),
    )
}

/// Whether a `filament_map_mode` is a map set by hand: "Manual", and
/// "Nozzle Manual" (review change R3, work/cppfix/pin/RULE_NOTES.md): the
/// pinned reference's validation (Print.cpp l.2575, l.2721, l.2892), its
/// live-AMS guard (ToolOrdering.cpp l.2145) and its printer-change reset
/// (NozzleProcess.cpp l.144) all take Nozzle Manual as binding, only its
/// grouping (ToolOrdering.cpp `get_recommended_filament_maps`, which tests
/// `fmmManual` alone) regroups it for flush, against the map its own
/// checks just passed (measured: h2c5_nozman_2211_pn, map 2,2,1,1 set by
/// hand, regrouped and refused by its per-layer check). Here it groups as
/// Manual does (`crate::grouping`).
pub(crate) fn hand_set(mode: &str) -> bool {
    matches!(mode, "Manual" | "Nozzle Manual")
}

/// Whether the filament map is worked out by the grouping: any
/// `filament_map_mode` not set by hand ([`hand_set`]; the reference's
/// default is "Auto For Flush", `reference_defaults`).
pub(crate) fn automatic(settings: &Settings) -> bool {
    !hand_set(
        settings
            .text("filament_map_mode")
            .unwrap_or("Auto For Flush"),
    )
}

/// Rule P, before the walls are laid: on an automatic filament map, a
/// pinned filament is put on the lowest extruder that can take its pin, in
/// `filament_map`, whatever the saved map says (review change R2: the one
/// extruder of a FORCED pin, the lowest of a FREE one), so the size it is
/// sliced for (`filament_size`, `crate::nozzle_process`) and every later
/// reading of its pin go by that extruder, its "pin extruder" (RULE.md);
/// the grouping then bars the extruders that cannot take it ([`pin_bars`],
/// with rule P2) and may put a FREE one on another that can. A plate printed object by object reads
/// this map as set by hand, the pin bars moving a used filament off an
/// extruder they keep it off (`crate::grouping::group`); this map is
/// settled for unused pinned filaments too, where RULE.md leaves their
/// entries. Unchanged where no extruder has a rack, on a manual map and on
/// a printer of fewer than two extruders.
///
/// On purpose not the pinned reference: it reads the pin through the
/// project's `filament_map` as saved, not the map the grouping works out
/// (ToolSlots.cpp l.497 `filament_rack_pin`, l.196 `physical_extruder_of`;
/// the grouping, ToolOrdering.cpp l.1985, knows nothing of pins), so a
/// pinned filament the grouping moves loses its pin without a word
/// (measured on h2c3_mix2_auto_pn: filament 1 pinned to 0.6, saved map
/// 1,2,1, printed from a 0.4 nozzle, map 1,0,1). A C++ fix PR is being
/// opened for it (aceRage/EdgeSlicer, PR 1163).
pub(crate) fn settle_automatic(settings: &mut Settings) {
    let racks = racks(settings);
    let extruders = numbers(settings, "nozzle_diameter").len();
    if !automatic(settings) || racks.iter().all(Vec::is_empty) || extruders < 2 {
        return;
    }
    let mut map: Vec<usize> = crate::nozzle_process::extruders_of(settings, extruders);
    let mut changed = false;
    for (filament, extruder) in map.iter_mut().enumerate() {
        let Some(allowed) = pin_extruders(settings, &racks, filament) else {
            continue;
        };
        if let Some(&lowest) = allowed.first()
            && *extruder != lowest
        {
            *extruder = lowest;
            changed = true;
        }
    }
    if changed {
        settings.insert(
            "filament_map",
            edge_config::Value::Many(map.iter().map(|e| (e + 1).to_string()).collect()),
        );
    }
}

/// Rule P's errors before the grouping, for the filaments the plate prints
/// (`used`, from 0) on an automatic map (RULE.md E1). A pin more than one
/// extruder can take is settled by the grouping before the walls are laid
/// (`crate::nozzle_process`, "sliced twice").
pub(crate) fn check_automatic(settings: &Settings, used: &[u32]) -> Result<(), Failure> {
    let racks = racks(settings);
    if !automatic(settings) || racks.iter().all(Vec::is_empty) || racks.len() < 2 {
        return Ok(());
    }
    for filament in used {
        let f = *filament as usize;
        let Some(allowed) = pin_extruders(settings, &racks, f) else {
            continue;
        };
        let slot = slot_pin(settings, f);
        // A slot no extruder shows: `validate`'s own message on the pin
        // extruder (the saved one here), as RULE.md has it.
        if allowed.is_empty() && slot > 0 {
            continue;
        }
        if allowed.is_empty() {
            return Err(format!(
                "Filament {} asks for a {} mm rack nozzle, but no extruder has one. \
                 (filament_rack_nozzle_diameter); no G-code was written",
                f + 1,
                size_text(size_pin(settings, &racks, f))
            )
            .into());
        }
    }
    Ok(())
}

/// The size each of the filaments `used` (from 0) prints with on `extruder`
/// where `on` puts it there: the one it is pinned to, else the extruder's
/// own (ToolSlots.cpp `rack_sizes_on_extruder`). None without a rack.
pub(crate) fn sizes_on(
    settings: &Settings,
    used: &[u32],
    extruder: usize,
    on: impl Fn(u32) -> bool,
) -> Vec<(u32, f64)> {
    let racks = racks(settings);
    let own = numbers(settings, "nozzle_diameter");
    let (Some(own), Some(false)) = (own.get(extruder), racks.get(extruder).map(Vec::is_empty))
    else {
        return Vec::new();
    };
    (used.iter().copied().filter(|filament| on(*filament)))
        .map(|filament| {
            let pin = size_pin(settings, &racks, filament as usize);
            (filament, if pin > 0.0 { pin } else { *own })
        })
        .collect()
}

/// Rules P and P2 in the grouping (work/cppfix/pin/RULE.md): for each
/// extruder, the used filaments (from 0) barred from it, over `limits`, the
/// filaments it cannot print already (from 0). None on a manual map, with
/// fewer than two extruders, or without a rack.
///
/// - P: a used pinned filament is barred from every extruder that cannot
///   take its pin; one barred from all (with `limits`) is refused (E2).
/// - P2 (owner, 2026-11-22: "keep them off"): an extruder whose FORCED
///   pinned filaments (those only it can take, review change R2) are all
///   of one size d keeps off it every other used filament that would print
///   there with another size (a pinned one, forced or free, its pinned
///   size; any other the extruder's own), unless
///   that would leave it no extruder; then it is left free, with a warning
///   ([`two_sizes_on_one_rack`]) if the grouping puts it there. The H2C's firmware will not change between rack
///   nozzles of two sizes in a print, so this keeps a pin on an automatic
///   map printable.
///
/// Both differ from the pinned reference on purpose; see
/// [`settle_automatic`].
pub(crate) fn pin_bars(
    settings: &Settings,
    used: &[u32],
    extruders: usize,
    limits: &[std::collections::BTreeSet<i32>],
) -> Result<Vec<std::collections::BTreeSet<u32>>, Failure> {
    let mut bars = vec![std::collections::BTreeSet::new(); extruders];
    let racks = racks(settings);
    if !automatic(settings) || racks.iter().all(Vec::is_empty) || extruders < 2 {
        return Ok(bars);
    }
    let limited = |bars: &[std::collections::BTreeSet<u32>], e: usize, f: u32| {
        bars[e].contains(&f) || limits.get(e).is_some_and(|set| set.contains(&(f as i32)))
    };
    // P.
    let mut pinned: Vec<(u32, Option<usize>, f64)> = Vec::new();
    for filament in used {
        let f = *filament as usize;
        let Some(allowed) = pin_extruders(settings, &racks, f) else {
            continue;
        };
        for (extruder, bar) in bars.iter_mut().enumerate() {
            if !allowed.contains(&extruder) {
                bar.insert(*filament);
            }
        }
        if (0..extruders).all(|e| limited(&bars, e, *filament)) {
            let slot = slot_pin(settings, f);
            return Err(if slot > 0 {
                format!(
                    "Filament {} is pinned to rack slot {slot}, but no extruder with that slot \
                     can print it.; no G-code was written",
                    f + 1
                )
            } else {
                format!(
                    "Filament {} is pinned to a {} mm rack nozzle, but no extruder that has one \
                     can print it.; no G-code was written",
                    f + 1,
                    size_text(size_pin(settings, &racks, f))
                )
            }
            .into());
        }
        // FORCED (one extruder can take it) or FREE (R2): only a forced
        // one says which size an extruder prints.
        let forced = (allowed.len() == 1).then(|| allowed[0]);
        pinned.push((*filament, forced, size_pin(settings, &racks, f)));
    }
    // P2.
    let nozzles = numbers(settings, "nozzle_diameter");
    for extruder in 0..extruders {
        let mut sizes: Vec<f64> = Vec::new();
        for (_, forced, size) in &pinned {
            if *forced == Some(extruder) && !sizes.iter().any(|d| same(*d, *size)) {
                sizes.push(*size);
            }
        }
        let [d] = sizes[..] else {
            continue;
        };
        for filament in used {
            if limited(&bars, extruder, *filament) {
                continue;
            }
            let size = (pinned.iter())
                .find(|(f, _, _)| f == filament)
                .map_or_else(|| nozzles.get(extruder).copied().unwrap_or(0.0), |p| p.2);
            if same(size, d) {
                continue;
            }
            if (0..extruders).all(|e| e == extruder || limited(&bars, e, *filament)) {
                continue;
            }
            bars[extruder].insert(*filament);
        }
    }
    Ok(bars)
}

/// The place in `nozzles` of `extruder`'s rack slot `slot` (from 1)
/// (`rack_slot_nozzle_index`). The list is by physical slot
/// ([`crate::grouping`] numbers it so), so it is that extruder's `slot`-th
/// nozzle.
fn slot_index(nozzles: &[NozzleInfo], extruder: i32, slot: usize) -> Option<usize> {
    (0..nozzles.len())
        .filter(|n| nozzles[*n].extruder_id == extruder)
        .nth(slot.checked_sub(1)?)
}

/// The size `filament` (from 0) prints with on `extruder` (from 0): the
/// rack size it is pinned to where that extruder's rack has it, else the
/// extruder's own ([`filament_size`] for the extruder the grouping put it
/// on, which on an automatic map is not the saved `filament_map`'s).
fn size_on(
    settings: &Settings,
    racks: &[Vec<RackNozzle>],
    filament: usize,
    extruder: usize,
) -> f64 {
    let nozzles = numbers(settings, "nozzle_diameter");
    let own = nozzles.get(extruder).copied().unwrap_or(0.0);
    let Some(rack) = racks.get(extruder).filter(|rack| !rack.is_empty()) else {
        return own;
    };
    let slot = slot_pin(settings, filament);
    let pin = if slot > 0 {
        rack.get(slot - 1).map_or(0.0, |nozzle| nozzle.diameter)
    } else {
        sizes_set(settings).get(filament).copied().unwrap_or(0.0)
    };
    if pin <= 0.0 {
        return own;
    }
    rack.iter()
        .find(|nozzle| same(nozzle.diameter, pin))
        .map_or(own, |nozzle| nozzle.diameter)
}

/// ToolSlots.cpp `pin_rack_nozzle_diameters`: a used filament pinned to a
/// slot goes to that slot's nozzle of the extruder the grouping put it on;
/// on a rack of mixed sizes, one on a nozzle of another size than it is
/// sliced for goes to a nozzle of its extruder of that size. Returns how
/// many moved.
///
/// Where a filament pinned to a size goes differs from the pinned
/// reference on purpose (owner: "we should spread the pinned filaments
/// sharing a nozzle one if another one is unused"; rule S of
/// work/cppfix/pin/RULE.md, to the letter): the reference moves it to the
/// FIRST nozzle of its size (ToolSlots.cpp l.619-669), so two filaments
/// pinned to 0.6 share one 0.6 nozzle and flush into each other though
/// another 0.6 stands unused (h2c3_mix4_2211_pn: map 2,2,0,0 with slot 4 a
/// free 0.6). A C++ fix PR is being opened for it (aceRage/EdgeSlicer,
/// PR 1163).
///
/// Pass A, used filaments in order: a slot pin to its slot; on a rack of
/// mixed sizes, a filament already on its size stays (but one pinned to a
/// size, on the nozzle a lower size-pinned filament stayed on, waits for
/// pass B: RULE.md step 3b), one not pinned to a size goes to the first
/// nozzle of its size (one its thickness fits, and of its current nozzle's
/// kind, where there is one), as the reference; one pinned to a size waits for pass B. Pass B, those
/// in order: of the nozzles of its extruder of its size, the one with the
/// least (not fit for its thickness, other kind, in use, not its current one, number), "in use" being
/// given to a used filament other than the ones of pass B not placed yet.
/// So a free nozzle of the size first, the lowest slot; when every one is
/// in use, the one it is on (3b) or else the lowest (shared).
pub(crate) fn pin(settings: &Settings, result: &mut GroupResult) -> usize {
    let racks = racks(settings);
    let slot_pins = has_slot_pins(settings);
    let mixed = mixed_sizes(&racks);
    if !mixed && !slot_pins {
        return 0;
    }
    let now_of = |result: &GroupResult, f: usize| -> Option<(i32, NozzleInfo)> {
        let current = *result.map.get(f)?;
        let now = usize::try_from(current)
            .ok()
            .and_then(|n| result.nozzles.get(n))
            .cloned()?;
        Some((current, now))
    };
    let of_size = |result: &GroupResult, f: usize, extruder: i32, want: f64| -> Vec<usize> {
        let kept = kind_pin(settings, f);
        (0..result.nozzles.len())
            .filter(|n| {
                let nozzle = &result.nozzles[*n];
                nozzle.extruder_id == extruder
                    && !closed(settings, extruder.max(0) as usize, nozzle.volume_type)
                    && kept.is_none_or(|kind| kind == nozzle.volume_type)
                    && positive(&nozzle.diameter).is_some_and(|d| same(d, want))
            })
            .collect()
    };
    let mut moved = 0;
    let mut movers = Vec::new();
    let mut stayed: Vec<i32> = Vec::new();
    for filament in result.used.clone() {
        let f = filament as usize;
        let Some((current, now)) = now_of(result, f) else {
            continue;
        };
        let slot = if slot_pins { slot_pin(settings, f) } else { 0 };
        if slot > 0
            && let Some(target) = slot_index(&result.nozzles, now.extruder_id.max(0), slot)
        {
            if target as i32 != current {
                result.map[f] = target as i32;
                moved += 1;
            }
            continue;
        }
        if !mixed {
            continue;
        }
        let want = size_on(settings, &racks, f, now.extruder_id.max(0) as usize);
        let pinned = size_pin(settings, &racks, f) > 0.0;
        if positive(&now.diameter).is_some_and(|have| same(have, want)) {
            // 3b: a size-pinned filament on the nozzle a lower one pinned to
            // a size stayed on moves too, if a nozzle of its size is free.
            if pinned && stayed.contains(&current) {
                movers.push(f);
            } else if pinned {
                stayed.push(current);
            }
            continue;
        }
        if pinned {
            movers.push(f);
            continue;
        }
        let candidates = of_size(result, f, now.extruder_id, want);
        let target = candidates.iter().min_by_key(|n| {
            let kind = result.nozzles[**n].volume_type;
            (!fits(settings, result, kind, f), kind != now.volume_type)
        });
        if let Some(target) = target {
            result.map[f] = *target as i32;
            moved += 1;
        }
    }
    for (place, f) in movers.iter().copied().enumerate() {
        let Some((current, now)) = now_of(result, f) else {
            continue;
        };
        let want = size_on(settings, &racks, f, now.extruder_id.max(0) as usize);
        let waiting = &movers[place..];
        let in_use = |n: usize| {
            (result.used.iter())
                .map(|other| *other as usize)
                .filter(|other| !waiting.contains(other))
                .any(|other| result.map.get(other) == Some(&(n as i32)))
        };
        let target = of_size(result, f, now.extruder_id, want)
            .into_iter()
            .min_by_key(|n| {
                let kind = result.nozzles[*n].volume_type;
                (
                    !fits(settings, result, kind, f),
                    kind != now.volume_type,
                    in_use(*n),
                    *n as i32 != current,
                    *n,
                )
            });
        if let Some(target) = target {
            result.map[f] = target as i32;
            if target as i32 != current {
                moved += 1;
            }
        }
    }
    moved
}

/// ToolSlots.cpp `check_rack_nozzle_diameters`, which the reference throws
/// (ToolOrdering.cpp l.2155): every used filament prints on a nozzle of the
/// size its walls were laid for.
pub(crate) fn check(settings: &Settings, result: &GroupResult) -> Result<(), Failure> {
    let racks = racks(settings);
    if !mixed_sizes(&racks) {
        return Ok(());
    }
    for filament in &result.used {
        let Some(have) = result
            .nozzle_for(i64::from(*filament))
            .and_then(|nozzle| positive(&nozzle.diameter))
        else {
            continue;
        };
        let want = filament_size(settings, &racks, *filament as usize);
        if !same(have, want) {
            return Err(format!(
                "Filament {} was sliced for a {} mm nozzle, but the nozzle grouping prints it \
                 with a {} mm rack nozzle.; no G-code was written",
                filament + 1,
                size_text(want),
                size_text(have)
            )
            .into());
        }
    }
    Ok(())
}

/// Whether a grouping has the filaments of one extruder of two on rack
/// nozzles of two sizes, which the H2C's firmware refuses to change between
/// in a print (ToolSlots.cpp `rack_group_mixes_nozzle_diameters`): sliced as
/// the reference does, with its warning. False on a printer of one extruder
/// (the H3C, the P3C), of which that is not known.
pub(crate) fn two_sizes_on_one_rack(settings: &Settings, result: &GroupResult) -> bool {
    let counts = counts(settings);
    if numbers(settings, "nozzle_diameter").len() != 2 {
        return false;
    }
    (0..2).any(|extruder| {
        let sizes: Vec<f64> = (result.used.iter())
            .filter_map(|filament| result.nozzle_for(i64::from(*filament)))
            .filter(|nozzle| nozzle.extruder_id == extruder)
            .filter_map(|nozzle| positive(&nozzle.diameter))
            .collect();
        counts
            .get(extruder as usize)
            .is_some_and(|count| *count > 1)
            && sizes.iter().any(|size| !same(*size, sizes[0]))
    })
}

/// What there is to say of nozzles of two sizes on a Bambu Lab printer whose
/// firmware is not known to take them (Print.cpp `validate`): the filaments
/// `used`, from 1, print from a left and a right nozzle that differ (known to
/// work on the H2D), and the rack holds nozzles that do. The reference says
/// the first of two filaments of one rack too.
pub(crate) fn untried(settings: &Settings, used: &[usize], bambu: bool) -> Vec<Warning> {
    let racks = racks(settings);
    let h2d = (settings.text("printer_model")).is_some_and(|own| own.starts_with("Bambu Lab H2D"));
    let nozzles: Vec<(usize, f64)> = (used.iter())
        .filter_map(|filament| filament.checked_sub(1))
        .map(|at| {
            (
                extruder_of(settings, at),
                filament_size(settings, &racks, at),
            )
        })
        .collect();
    let sides = bambu
        && !h2d
        && (nozzles.iter())
            .any(|one| (nozzles.iter()).any(|other| one.0 != other.0 && !same(one.1, other.1)));
    (sides.then_some(Warning::LeftAndRight).into_iter())
        .chain(mixed_sizes(&racks).then_some(Warning::MixedRack))
        .collect()
}

/// ToolSlots.cpp `physical_nozzle_properties`, for a printer with a rack
/// set by hand of mixed sizes, or of nozzles of two sizes with a rack
/// (`emit_physical_nozzle_properties`): every nozzle, an extruder's rack
/// one by one, "0.4-standard,0.6-standard". None elsewhere, where the
/// writer's own (one to an extruder) serves.
pub(crate) fn physical_nozzles(settings: &Settings) -> Option<String> {
    let racks = racks(settings);
    let nozzles = numbers(settings, "nozzle_diameter");
    if racks.iter().all(Vec::is_empty) || (nozzles.len() < 2 && !mixed_sizes(&racks)) {
        return None;
    }
    let semm = settings
        .flag("single_extruder_multi_material")
        .ok()
        .flatten()
        == Some(true);
    let extruders_differ = !semm && nozzles.iter().any(|d| !same(*d, nozzles[0]));
    if !mixed_sizes(&racks) && !extruders_differ {
        return None;
    }
    let mut out = Vec::new();
    for (extruder, size) in nozzles.iter().enumerate() {
        match racks.get(extruder).filter(|rack| !rack.is_empty()) {
            Some(rack) => {
                out.extend(rack.iter().map(|nozzle| {
                    format!("{}-{}", size_text(nozzle.diameter), word_of(nozzle.kind))
                }))
            }
            None => out.push(format!(
                "{}-{}",
                size_text(*size),
                word_of(extruder_kind(settings, extruder))
            )),
        }
    }
    Some(out.join(","))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn many(values: &[&str]) -> edge_config::Value {
        edge_config::Value::Many(values.iter().map(|v| (*v).to_owned()).collect())
    }

    fn h2c() -> Settings {
        let mut settings = Settings::from_json(
            r#"{"nozzle_diameter": ["0.4", "0.4"], "extruder_max_nozzle_count": ["1", "6"],
                "nozzle_volume_type": ["Standard", "Standard"],
                "filament_diameter": ["1.75", "1.75", "1.75"],
                "filament_map": ["2", "2", "1"]}"#,
        )
        .unwrap();
        settings.insert("filament_rack_nozzle_diameter", many(&["0"]));
        settings
    }

    #[test]
    fn rack_texts_are_read() {
        let rack = parse(" 0.4, 0.6:high_flow ,x, 0.8:odd,,");
        assert_eq!(rack.len(), 3);
        assert_eq!(rack[1].kind, VolumeType::HIGH_FLOW);
        assert!(rack[1].kind_given && !rack[2].kind_given);
        assert_eq!(rack[2].diameter, 0.8);
    }

    /// The project's text over the printer's over the machine's own.
    #[test]
    fn the_project_wins_over_the_printer_over_the_machine() {
        let mut settings = h2c();
        assert_eq!(
            text_of(&settings, 1),
            ("0.4,0.4,0.4,0.4,0.4,0.4".into(), None)
        );
        assert_eq!(text_of(&settings, 0).0, "");
        settings.insert("extruder_rack_nozzle_diameter", many(&["", "0.4,0.6"]));
        assert_eq!(racks(&settings)[1].len(), 2);
        settings.insert("extruder_rack_nozzle_override", many(&["", "0.4,0.4,0.8"]));
        let (text, key) = text_of(&settings, 1);
        assert_eq!(
            (text.as_str(), key),
            ("0.4,0.4,0.8", Some("extruder_rack_nozzle_override"))
        );
        assert!(mixed_sizes(&racks(&settings)));
        assert!(racks(&settings)[0].is_empty());
    }

    #[test]
    fn a_pinned_filament_prints_with_its_pins_size() {
        let mut settings = h2c();
        settings.insert(
            "extruder_rack_nozzle_override",
            many(&["", "0.4,0.6,0.4,0.8"]),
        );
        settings.insert("filament_rack_nozzle_diameter", many(&["0.6", "0", "0.8"]));
        let racks = racks(&settings);
        assert_eq!(filament_size(&settings, &racks, 0), 0.6);
        assert_eq!(filament_size(&settings, &racks, 1), 0.4);
        // On the left, whose has no rack: the pin cannot apply, and the
        // plate is refused (review change R4).
        assert_eq!(filament_size(&settings, &racks, 2), 0.4);
        let said = validate(&settings, &[2]).unwrap_err().to_string();
        assert!(
            said.starts_with(
                "Filament 3 asks for a 0.8 mm rack nozzle, but the Left extruder has none."
            ),
            "{said}"
        );
        // A 0.4 pin there is its own size: fine.
        settings.insert("filament_rack_nozzle_diameter", many(&["0.6", "0", "0.4"]));
        validate(&settings, &[2]).unwrap();
        // A slot pin wins over a size pin: slot 4 is the 0.8.
        settings.insert("filament_rack_nozzle_slot", many(&["4", "0", "0"]));
        assert_eq!(filament_size(&settings, &racks, 0), 0.8);
        validate(&settings, &[0, 1, 2]).unwrap();
    }

    /// The places of a Hybrid extruder nobody has named, from its counts.
    #[test]
    fn a_hybrid_rack_is_what_its_counts_say() {
        let mut settings = h2c();
        settings.insert("nozzle_volume_type", many(&["Standard", "Hybrid"]));
        assert!(racks(&settings)[1].is_empty());
        let counts = many(&["Standard#1", "High Flow#2|Standard#3"]);
        settings.insert("extruder_nozzle_stats", counts);
        let (text, key) = text_of(&settings, 1);
        assert_eq!(text, "0.4,0.4,0.4,0.4:high_flow,0.4:high_flow");
        assert_eq!(key, Some("extruder_nozzle_stats"));
        assert_eq!(
            flows(&settings),
            [vec![false], vec![false, false, false, true, true]]
        );
        // What is named goes before what is counted.
        let named = many(&["", "0.4:high_flow,0.4"]);
        settings.insert("extruder_rack_nozzle_override", named);
        assert_eq!(flows(&settings)[1], [true, false]);
    }

    /// `filament_volume_map`: read where it was made by hand, and only on a
    /// rack of several kinds.
    #[test]
    fn a_filament_is_kept_to_a_kind_of_nozzle() {
        let mut settings = h2c();
        let mixed = many(&["", "0.4,0.4,0.4:high_flow"]);
        settings.insert("extruder_rack_nozzle_override", mixed);
        let pins = |settings: &Settings| -> Vec<Option<VolumeType>> {
            (0..3).map(|at| kind_pin(settings, at)).collect()
        };
        let (standard, high) = (Some(VolumeType::STANDARD), Some(VolumeType::HIGH_FLOW));
        for (mode, list, kept) in [
            // The setting's default says nothing.
            ("Manual", &["0"][..], [None, None, None]),
            ("Manual", &["0", "1", "1"], [standard, high, high]),
            ("Manual", &["2", "1"], [None, high, None]),
            // What an automatic grouping left behind.
            ("Auto For Flush", &["0", "1", "1"], [None, None, None]),
            ("Auto For Flush", &["0", "1", "2"], [standard, high, None]),
            (
                "Auto For Flush",
                &["0", "1", "1", "2"],
                [standard, high, high],
            ),
        ] {
            settings.insert("filament_map_mode", edge_config::Value::One(mode.into()));
            settings.insert("filament_volume_map", many(list));
            assert_eq!(pins(&settings), kept, "{mode} {list:?}");
        }
        // A place decides its kind.
        settings.insert("filament_rack_nozzle_slot", many(&["1", "0", "0"]));
        assert_eq!(pins(&settings), [None, high, high]);
        settings.insert("extruder_rack_nozzle_override", many(&["", ""]));
        assert_eq!(pins(&settings), [None, None, None]);
    }

    #[test]
    fn racks_the_engine_cannot_print_are_refused() {
        let mut settings = h2c();
        settings.insert("extruder_rack_nozzle_override", many(&["", "0.6,0.6"]));
        let said = validate(&settings, &[0]).unwrap_err().to_string();
        assert!(said.contains("0.4 mm is not one of its rack"), "{said}");
        settings.insert(
            "extruder_rack_nozzle_override",
            many(&["", "0.4,0.4:e3d_high_flow"]),
        );
        settings.insert(
            "extruder_variant_list",
            many(&[
                "Direct Drive Standard,Direct Drive E3D High Flow",
                "Direct Drive Standard,Direct Drive High Flow",
            ]),
        );
        // A kind its presets have no values for may be in the rack, not be
        // all there is.
        validate(&settings, &[0]).unwrap();
        settings.insert(
            "extruder_rack_nozzle_override",
            many(&["", "0.4:e3d_high_flow"]),
        );
        let said = validate(&settings, &[0]).unwrap_err().to_string();
        assert!(
            said.contains("rack holds E3D High Flow nozzles alone"),
            "{said}"
        );
        settings.insert("extruder_rack_nozzle_override", many(&["0.4,0.4", ""]));
        let said = validate(&settings, &[0]).unwrap_err().to_string();
        assert!(said.contains("lists 2 nozzles, but it holds 1"), "{said}");
        settings.insert("extruder_rack_nozzle_override", many(&["", "0.4,0.6"]));
        settings.insert("filament_rack_nozzle_diameter", many(&["0.8"]));
        let said = validate(&settings, &[0]).unwrap_err().to_string();
        assert!(said.contains("asks for a 0.8 mm rack nozzle"), "{said}");
        settings.insert("filament_rack_nozzle_diameter", many(&["0"]));
        settings.insert("filament_rack_nozzle_slot", many(&["0", "0", "2"]));
        let said = validate(&settings, &[2]).unwrap_err().to_string();
        assert!(said.contains("Left slot 2, but that rack has 0"), "{said}");
        // Without a rack a pin does nothing.
        assert!(any_pins_of(&settings, &[2]));
        settings.insert("extruder_max_nozzle_count", many(&["1", "1"]));
        settings.insert("extruder_rack_nozzle_override", many(&["", ""]));
        settings.insert("filament_rack_nozzle_diameter", many(&["0.8"]));
        assert!(!any_pins_of(&settings, &[0, 2]) && any_pins_kept(&settings));
        validate(&settings, &[0, 2]).unwrap();
    }

    /// Rule P (work/cppfix/pin/RULE.md): which extruders can take a pin,
    /// the pin extruder put into the map on an automatic map, E1, and the
    /// extruders barred in the grouping.
    #[test]
    fn a_pin_on_an_automatic_map_goes_to_an_extruder_that_can_take_it() {
        let mut settings = h2c();
        settings.insert(
            "extruder_rack_nozzle_override",
            many(&["", "0.4,0.6,0.4,0.6"]),
        );
        settings.insert("filament_map", many(&["1", "1", "1"]));
        settings.insert("filament_rack_nozzle_diameter", many(&["0.6", "0.4", "0"]));
        let racks = racks(&settings);
        assert_eq!(pin_extruders(&settings, &racks, 0), Some(vec![1]));
        // 0.4: the left's own nozzle and in the right's rack.
        assert_eq!(pin_extruders(&settings, &racks, 1), Some(vec![0, 1]));
        assert_eq!(pin_extruders(&settings, &racks, 2), None);
        // A slot belongs to the one extruder that shows it.
        settings.insert("filament_rack_nozzle_slot", many(&["0", "0", "4"]));
        assert_eq!(pin_extruders(&settings, &racks, 2), Some(vec![1]));
        // A manual map is left as it is.
        let mut manual = settings.clone();
        manual.insert(
            "filament_map_mode",
            edge_config::Value::One("Manual".into()),
        );
        settle_automatic(&mut manual);
        assert_eq!(manual.texts("filament_map").unwrap(), ["1", "1", "1"]);
        let bars = pin_bars(&manual, &[0, 1, 2], 2, &[]).unwrap();
        assert!(bars.iter().all(std::collections::BTreeSet::is_empty));
        // Automatic (the default): filaments 1 and 3 can only go right, 2
        // keeps its saved extruder, which can take it.
        settle_automatic(&mut settings);
        assert_eq!(settings.texts("filament_map").unwrap(), ["2", "1", "2"]);
        assert_eq!(filament_size(&settings, &racks, 0), 0.6);
        // P bars 1 and 3 from the left; P2: the right's pins are all 0.6,
        // so filament 2 (pinned 0.4, its pin extruder the left) is kept off
        // it; the left's are its own 0.4, which bars nothing more.
        let bars = pin_bars(&settings, &[0, 1, 2], 2, &[]).unwrap();
        assert_eq!(bars, [[0, 2].into(), [1].into()]);
        check_automatic(&settings, &[0, 1, 2]).unwrap();
        validate(&settings, &[0, 1, 2]).unwrap();
        // E1: no extruder can take the pin.
        settings.insert("filament_rack_nozzle_diameter", many(&["0.8", "0", "0"]));
        let said = check_automatic(&settings, &[0]).unwrap_err().to_string();
        assert!(
            said.starts_with("Filament 1 asks for a 0.8 mm rack nozzle, but no extruder has one."),
            "{said}"
        );
        settings.insert("filament_rack_nozzle_slot", many(&["0", "0", "6"]));
        // A slot no extruder shows: the existing message, on the pin
        // extruder (RULE.md, CHANGED).
        check_automatic(&settings, &[2]).unwrap();
        let said = validate(&settings, &[2]).unwrap_err().to_string();
        assert!(
            said.starts_with("Filament 3 is set to print on Right slot 6, but that rack has 4"),
            "{said}"
        );
        // An unused filament's pin is not checked.
        check_automatic(&settings, &[1]).unwrap();
    }

    /// Printed object by object a rack pin moves a filament on the plate's
    /// map; one kept on the other side by hand is refused, not moved.
    #[test]
    fn a_rack_pin_does_not_move_a_filament_kept_on_a_side() {
        let mut settings = h2c();
        settings.insert(
            "extruder_rack_nozzle_override",
            many(&["", "0.4,0.6,0.4,0.6"]),
        );
        settings.insert("filament_map", many(&["1", "1", "1"]));
        settings.insert("filament_rack_nozzle_diameter", many(&["0.6", "0", "0"]));
        let grouped = |settings: &Settings| {
            crate::grouping::group(
                settings,
                vec![vec![0, 1]; 2],
                &Default::default(),
                None,
                true,
                &[],
                &Default::default(),
            )
        };
        let map = grouped(&settings).unwrap().input.manual_map;
        assert_eq!(map[..2], [2, 1]);
        settings.insert("filament_side_pin", many(&["2", "0", "0"]));
        assert_eq!(grouped(&settings).unwrap().input.manual_map[..2], [2, 1]);
        settings.insert("filament_side_pin", many(&["1", "0", "0"]));
        let said = match grouped(&settings) {
            Err(said) => said.to_string(),
            Ok(_) => panic!("moved to the right"),
        };
        assert!(
            said.contains("filament 1 is set to print on the left"),
            "{said}"
        );
    }

    /// The layer heights go by the finest nozzle that prints, and by a rack
    /// nozzle's own window.
    #[test]
    fn the_layer_heights_are_the_finest_nozzles_that_prints() {
        let mut settings = Settings::default();
        settings.insert("nozzle_diameter", many(&["0.4", "0.2", "0.4"]));
        settings.insert("filament_diameter", many(&["1.75", "1.75", "1.75"]));
        settings.insert("min_layer_height", many(&["0.08", "0.04", "0.08"]));
        settings.insert("max_layer_height", many(&["0.28", "0.14", "0.28"]));
        let of = |settings: &Settings, used: &[usize]| {
            let limits = height_limits(settings, used).unwrap();
            (limits.least, limits.most, limits.rack)
        };
        assert_eq!(of(&settings, &[1, 2]), (0.04, 0.14, None));
        assert_eq!(of(&settings, &[1, 3]), (0.08, 0.28, None));
        // Nothing known of the plate: all of them.
        assert_eq!(of(&settings, &[]), (0.04, 0.28, None));
        assert_eq!(height_limits(&Settings::default(), &[1]), None);

        let mut settings = h2c();
        settings.insert("min_layer_height", many(&["0.08", "0.08"]));
        settings.insert("max_layer_height", many(&["0.28", "0.28"]));
        assert_eq!(of(&settings, &[3]), (0.08, 0.28, None));
        settings.insert(
            "extruder_rack_nozzle_override",
            many(&["", "0.4,0.6,0.4,0.6"]),
        );
        settings.insert("filament_rack_nozzle_diameter", many(&["0.6", "0.4", "0"]));
        settings.insert("filament_map", many(&["2", "2", "2"]));
        let (least, most, rack) = of(&settings, &[1]);
        assert_eq!(rack, Some((0.6, 1)));
        assert!((least - 0.12).abs() < 1e-9 && (most - 0.42).abs() < 1e-9);
        assert_eq!(of(&settings, &[1, 2]), (0.08, 0.28, None));
    }

    /// Rule P2 (RULE.md, with review change R2): an extruder its FORCED
    /// pins put on one size keeps the filaments of another size off, unless
    /// they could go nowhere else; the saved map plays no part.
    #[test]
    fn filaments_of_another_size_are_kept_off_a_pinned_rack() {
        let mut settings = h2c();
        settings.insert(
            "extruder_rack_nozzle_override",
            many(&["", "0.4,0.6,0.4,0.6"]),
        );
        settings.insert("filament_rack_nozzle_diameter", many(&["0.6", "0.4", "0"]));
        let all = [0, 1, 2];
        // Filament 1's 0.6 is FORCED right; filament 2's 0.4 FREE (the
        // left's own size, and in the right's rack), so it does not count
        // towards the right's size: the right is all 0.6 and filaments 2
        // (0.4) and 3 (the right's own 0.4) are kept off it, whatever the
        // saved map (before R2, saved 2,2,1 put filament 2's 0.4 in it).
        for saved in [["2", "2", "1"], ["2", "1", "1"], ["1", "2", "1"]] {
            let mut settings = settings.clone();
            settings.insert("filament_map", many(&saved));
            settle_automatic(&mut settings);
            // A FREE pin's extruder before the grouping: the lowest.
            assert_eq!(settings.texts("filament_map").unwrap()[..2], ["2", "1"]);
            let bars = pin_bars(&settings, &all, 2, &[]).unwrap();
            assert_eq!(bars, [[0].into(), [1, 2].into()]);
        }
        settings.insert("filament_map", many(&["2", "1", "1"]));
        // Filament 3 cannot print on the left: it is left free (the
        // grouping may then put two sizes on the rack, refused later).
        let limits = [std::collections::BTreeSet::from([2]), Default::default()];
        let bars = pin_bars(&settings, &all, 2, &limits).unwrap();
        assert_eq!(bars, [[0].into(), [1].into()]);
        // E2: filament 1 can only take the right, which it cannot print on.
        let limits = [Default::default(), std::collections::BTreeSet::from([0])];
        let said = pin_bars(&settings, &all, 2, &limits)
            .unwrap_err()
            .to_string();
        assert!(
            said.starts_with(
                "Filament 1 is pinned to a 0.6 mm rack nozzle, but no extruder that has one can \
                 print it."
            ),
            "{said}"
        );
        // A manual map: nothing.
        settings.insert(
            "filament_map_mode",
            edge_config::Value::One("Manual".into()),
        );
        let bars = pin_bars(&settings, &all, 2, &[]).unwrap();
        assert!(bars.iter().all(std::collections::BTreeSet::is_empty));
    }

    fn nozzles(sizes: &[(&str, i32)]) -> Vec<NozzleInfo> {
        (sizes.iter().enumerate())
            .map(|(n, (diameter, extruder))| NozzleInfo {
                diameter: (*diameter).to_owned(),
                volume_type: VolumeType::STANDARD,
                extruder_id: *extruder,
                group_id: n as i32,
            })
            .collect()
    }

    #[test]
    fn filaments_go_to_nozzles_of_their_size_and_slot() {
        let mut settings = h2c();
        settings.insert(
            "extruder_rack_nozzle_override",
            many(&["", "0.4,0.6,0.4,0.6"]),
        );
        settings.insert("filament_rack_nozzle_diameter", many(&["0.6", "0", "0"]));
        settings.insert("filament_map", many(&["2", "2", "1"]));
        let list = nozzles(&[("0.4", 0), ("0.4", 1), ("0.6", 1), ("0.4", 1), ("0.6", 1)]);
        // The grouping put filament 1 on a 0.4 and filament 2 on a 0.6.
        let mut result = GroupResult::create(vec![3, 4, 0], list.clone(), vec![0, 1, 2]).unwrap();
        assert!(check(&settings, &result).is_err());
        assert_eq!(pin(&settings, &mut result), 2);
        assert_eq!(result.map, [2, 1, 0]);
        check(&settings, &result).unwrap();
        assert!(two_sizes_on_one_rack(&settings, &result));
        let mut one_extruder = settings.clone();
        one_extruder.insert("nozzle_diameter", many(&["0.4"]));
        assert!(!two_sizes_on_one_rack(&one_extruder, &result));
        // The file's list of every nozzle (h2c3_mix2_211_pn, the reference's).
        assert_eq!(
            physical_nozzles(&settings).unwrap(),
            "0.4-standard,0.4-standard,0.6-standard,0.4-standard,0.6-standard"
        );
        // Slot pins, on a rack of one size too.
        let mut settings = h2c();
        settings.insert("filament_rack_nozzle_slot", many(&["1", "1", "0"]));
        let list = nozzles(&[("0.4", 0), ("0.4", 1), ("0.4", 1), ("0.4", 1)]);
        let mut result = GroupResult::create(vec![3, 2, 0], list, vec![0, 1, 2]).unwrap();
        assert_eq!(pin(&settings, &mut result), 2);
        assert_eq!(result.map, [1, 1, 0]);
        assert!(!two_sizes_on_one_rack(&settings, &result));
    }

    fn four_filaments(sizes: &[&str], slots: &[&str]) -> Settings {
        let mut settings = h2c();
        settings.insert(
            "extruder_rack_nozzle_override",
            many(&["", "0.4,0.6,0.4,0.6"]),
        );
        settings.insert("filament_diameter", many(&["1.75"; 4]));
        settings.insert("filament_map", many(&["2", "2", "2", "1"]));
        settings.insert("filament_rack_nozzle_diameter", many(sizes));
        settings.insert("filament_rack_nozzle_slot", many(slots));
        settings
    }

    /// Rule S (work/cppfix/pin/RULE.md, its worked examples 1-3 on the
    /// rack 0.4,0.6,0.4,0.6: nozzles 0 left, 1-4 the right's slots).
    fn spread(sizes: &[&str], slots: &[&str], map: Vec<i32>) -> Vec<i32> {
        let settings = four_filaments(sizes, slots);
        let list = nozzles(&[("0.4", 0), ("0.4", 1), ("0.6", 1), ("0.4", 1), ("0.6", 1)]);
        let used = (0..map.len() as u32).collect();
        let mut result = GroupResult::create(map, list, used).unwrap();
        pin(&settings, &mut result);
        check(&settings, &result).unwrap();
        result.map
    }

    #[test]
    fn filaments_pinned_to_a_size_spread_over_its_free_nozzles() {
        let none = ["0"; 4];
        // 1: two pinned to 0.6 with two free 0.6 nozzles: one to each (the
        // reference: both on the first).
        let six = ["0.6", "0.6", "0", "0"];
        assert_eq!(spread(&six, &none, vec![1, 3, 0, 0]), [2, 4, 0, 0]);
        // 2: three pinned, two nozzles: the third shares the lowest.
        let six3 = ["0.6", "0.6", "0.6", "0"];
        assert_eq!(spread(&six3, &none, vec![1, 1, 3, 0]), [2, 4, 2, 0]);
        // 3: one already on its size stays; the other to the free one.
        assert_eq!(spread(&six, &none, vec![4, 1, 0, 0]), [4, 2, 0, 0]);
        // A slot pin is placed first and counts as in use, whatever order.
        let size2 = ["0", "0.6", "0", "0"];
        assert_eq!(
            spread(&size2, &["2", "0", "0", "0"], vec![1, 3, 0, 0]),
            [2, 4, 0, 0]
        );
        let size1 = ["0.6", "0", "0", "0"];
        assert_eq!(
            spread(&size1, &["0", "2", "0", "0"], vec![1, 1, 0, 0]),
            [4, 2, 0, 0]
        );
        // A slot pin keeps its slot even where it shares.
        assert_eq!(
            spread(&size1, &["0", "2", "0", "0"], vec![2, 1, 0, 0]),
            [2, 2, 0, 0]
        );
        // A filament still to move does not hold its nozzle: filament 1
        // takes slot 4, which filament 2 (pinned to 0.4) leaves.
        let mixed = ["0.6", "0.4", "0.6", "0"];
        assert_eq!(spread(&mixed, &none, vec![1, 4, 2, 0]), [4, 1, 2, 0]);
        // 3b (RULE.md, h2c4_onsize_2211's C++ grouping): two pinned to 0.6
        // left on one 0.6 by the grouping: the second to the free 0.6.
        assert_eq!(spread(&six, &none, vec![2, 2, 0, 0]), [2, 4, 0, 0]);
        // ... and stays where no other 0.6 is free.
        assert_eq!(spread(&six3, &none, vec![2, 2, 4, 0]), [2, 2, 4, 0]);
        // A filament not pinned goes to the first nozzle of its size, in use
        // or not, as the reference.
        assert_eq!(spread(&none, &none, vec![1, 2, 0, 0]), [1, 1, 0, 0]);
    }
}
