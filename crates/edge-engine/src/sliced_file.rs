//! A sliced file (`.gcode.3mf`) of a project: "Export plate sliced file"
//! and "Export all plate sliced file" (Plater.cpp `export_gcode_3mf`).
//! What the slice came to is read from the slice and from the G-code as
//! written, as the reference reads its own (bbs_3mf.cpp
//! `PlateData::parse_filament_info`, PartPlate.cpp `store_to_3mf_structure`,
//! Plater.cpp `generate_first_layer_bbox`); [`edge_3mf::write_sliced`]
//! lays it out.

use std::{collections::BTreeMap, path::Path};

use edge_3mf::{
    ObjectBox, Pictures, PlateBoxes, SliceFilament, SliceInfo, SliceNozzle, SlicedFile, SlicedPlate,
};
use edge_config::{Kind, Settings};

use crate::{Failure, Model, Saved, Saving, Sliced, toolpath};

/// One plate sliced, as it goes in a sliced file.
pub struct PlateSlice<'a> {
    /// Its number, from 1.
    pub plate: u32,
    pub sliced: &'a Sliced,
    pub gcode: &'a [u8],
    /// How long it prints, in seconds, as the G-code says.
    pub seconds: f64,
    /// How long its first layer takes, in seconds, without the start
    /// G-code (`Summary::first_layer_seconds`).
    pub first_layer_seconds: f64,
    /// The printer model's id in its vendor's files ("N1" for the Bambu
    /// Lab A1 mini; `Library::model_id`), which a Bambu printer and Bambu
    /// Connect match the file by: `printer_model_id` (Plater.cpp
    /// l.26748). Empty when the caller has no profiles to look in.
    pub printer_model_id: Option<String>,
}

/// The extruder each of `filaments` prints from, from 1, as the reference
/// reports it (bbs_3mf.cpp `reported_filament_maps`): the settings'
/// `filament_map`, except on a printer of several toolheads alike
/// (PrintConfig.cpp `is_identical_multi_extruder_printer`), where
/// filament i prints from toolhead i, round again past the last.
pub fn filament_maps(settings: &Settings, filaments: usize) -> Vec<u32> {
    let extruders = settings.texts("nozzle_diameter").map_or(1, <[String]>::len);
    let together = settings
        .texts("single_extruder_multi_material")
        .and_then(<[String]>::first)
        .is_some_and(|value| value == "1");
    let variants = settings.texts("extruder_variant_list").unwrap_or_default();
    let differ = extruders <= 2 && {
        let kinds: std::collections::BTreeSet<&str> = variants
            .iter()
            .take(extruders)
            .flat_map(|list| list.split(',').map(str::trim))
            .filter(|kind| !kind.is_empty())
            .collect();
        kinds.len() > 1
    };
    let identical = extruders >= 2 && !together && !differ;
    let mut maps: Vec<u32> = settings
        .texts("filament_map")
        .unwrap_or_default()
        .iter()
        .map(|value| value.trim().parse::<u32>().unwrap_or(1).max(1))
        .collect();
    if identical && maps.iter().all(|value| *value <= 1) {
        maps = (0..filaments)
            .map(|at| (at % extruders) as u32 + 1)
            .collect();
    }
    maps.resize(filaments.max(maps.len()), 1);
    maps.truncate(filaments.max(1));
    maps
}

/// The bed's surface as the G-code names it (PrintConfig.hpp
/// `bed_type_to_gcode_string`).
fn bed_name(bed: &str) -> &'static str {
    match bed {
        "Supertack Plate" => "supertack_plate",
        "Cool Plate" => "cool_plate",
        "Textured Cool Plate" => "textured_cool_plate",
        "Engineering Plate" => "eng_plate",
        "High Temp Plate" => "hot_plate",
        "Textured PEI Plate" => "textured_plate",
        _ => "unknown",
    }
}

/// What the G-code's notes say of a print: each filament's length in mm
/// and weight in grams, by number from 1; the whole weight; whether
/// supports print on the tower.
#[derive(Clone, Debug, Default, PartialEq)]
struct Notes {
    used_mm: Vec<f64>,
    used_g: Vec<f64>,
    total_g: Option<f64>,
    support_on_tower: bool,
}

fn notes(gcode: &[u8]) -> Notes {
    let mut notes = Notes::default();
    let numbers = |text: &str| -> Vec<f64> {
        text.split(',')
            .map(|value| value.trim().parse().unwrap_or(0.0))
            .collect()
    };
    for line in gcode.split(|byte| *byte == b'\n') {
        let Some(line) = line.strip_prefix(b"; ") else {
            continue;
        };
        let Ok(line) = std::str::from_utf8(line) else {
            continue;
        };
        let line = line.trim_end();
        if let Some(rest) = line.strip_prefix("filament used [mm] = ") {
            notes.used_mm = numbers(rest);
        } else if let Some(rest) = line.strip_prefix("filament used [g] = ") {
            notes.used_g = numbers(rest);
        } else if let Some(rest) = line.strip_prefix("total filament used [g] = ") {
            notes.total_g = rest.trim().parse().ok();
        } else if let Some(rest) = line.strip_prefix("support_material_on_wipe_tower: ") {
            notes.support_on_tower = rest.trim() == "1";
        }
    }
    notes
}

/// An enum list of the settings as numbers, one for each extruder.
fn per_extruder(settings: &Settings, key: &str, names: &[&str], extruders: usize) -> Vec<i32> {
    let mut values: Vec<i32> = settings
        .texts(key)
        .unwrap_or_default()
        .iter()
        .map(|value| {
            names
                .iter()
                .position(|name| name == value)
                .map_or_else(|| value.parse().unwrap_or(0), |at| at as i32)
        })
        .collect();
    if values.is_empty() {
        values.push(0);
    }
    let last = *values.last().unwrap_or(&0);
    values.resize(extruders.max(values.len()), last);
    values
}

/// The nozzle a filament prints from on a printer whose filaments are grouped
/// onto nozzles, as the slice settled it (MultiNozzleUtils.hpp `NozzleInfo`).
#[derive(Clone, Debug, PartialEq)]
pub struct PrintedNozzle {
    /// The project's filament, from 0.
    pub filament: usize,
    /// The slicer's extruder, from 0 (left).
    pub extruder: usize,
    /// Its number among all the printer's nozzles (`group_id`): with no rack
    /// the extruder's.
    pub group: u32,
    /// Its place among its extruder's, from 1 (a rack's slot).
    pub place: usize,
    pub diameter: f64,
    /// Its kind by the setting's name ("High Flow").
    pub kind: &'static str,
}

impl Sliced {
    /// The nozzle of each filament the plate prints with, on a printer the
    /// reference groups filaments onto nozzles for (`groups_onto_nozzles`: a
    /// Bambu Lab printer of two extruders, with a nozzle rack, or whose one
    /// nozzle comes in several kinds); empty on any other. That it names any
    /// does not say the printer has a rack ([`crate::rack_places`] does).
    pub fn printed_nozzles(&self) -> Vec<PrintedNozzle> {
        let kinds = (self.settings.texts("nozzle_volume_type")).unwrap_or_default();
        let sizes = (self.settings.texts("nozzle_diameter")).unwrap_or_default();
        // The one nozzle of an extruder without a rack
        // (ToolOrdering.cpp `build_default_nozzle_list`).
        let own = |extruder: usize| -> Option<(&str, &str)> {
            Some((
                sizes.get(extruder)?.as_str(),
                kinds.get(extruder).map_or("Standard", String::as_str),
            ))
        };
        let places = crate::rack_places(&self.settings);
        let printed: std::collections::BTreeSet<usize> = (self.used.iter())
            .filter_map(|filament| filament.checked_sub(1))
            .collect();
        let map = self.plate_facts.nozzles.as_ref();
        if map.is_none() && !self.on_its_one_nozzle() {
            return Vec::new();
        }
        printed
            .into_iter()
            .filter_map(|filament| {
                let (extruder, group) = match map {
                    Some(map) => (
                        map.extruder(filament),
                        u32::try_from(*map.nozzles.get(filament)?).ok()?,
                    ),
                    None => (0, 0),
                };
                let (diameter, kind) = match map.filter(|map| !map.rack.is_empty()) {
                    Some(map) => (map.rack.get(group as usize))
                        .map(|(diameter, kind)| (diameter.as_str(), kind.as_str()))?,
                    None => own(extruder)?,
                };
                let before: usize = (places.iter().take(extruder))
                    .map(|rack| rack.len().max(1))
                    .sum();
                Some(PrintedNozzle {
                    filament,
                    extruder,
                    group,
                    place: (group as usize + 1).checked_sub(before)?,
                    diameter: diameter.trim().parse().ok()?,
                    kind: edge_group::VolumeType::from_name(kind)?.name(),
                })
            })
            .collect()
    }

    /// Whether the reference groups the plate's filaments onto the single
    /// nozzle of its one extruder (the P2S, H2S), which settles nothing here:
    /// not where several objects are printed one after another
    /// (ToolOrdering.cpp `reorder_extruders_for_minimum_flush_volume`,
    /// `is_sequential`), and then its file names no nozzle.
    fn on_its_one_nozzle(&self) -> bool {
        let one = (self.settings.texts("nozzle_diameter")).is_some_and(|sizes| sizes.len() == 1);
        let objects: std::collections::BTreeSet<usize> = (self.plate_facts.labels.iter())
            .map(|label| label.object)
            .collect();
        one && crate::pipeline::groups_onto_nozzles(&self.settings)
            && !(crate::sequential::by_object(&self.settings) && objects.len() > 1)
    }

    /// The extruder of each of the project's `filaments`, from 1, as the
    /// slice settled it: on an automatic map the project's own says nothing
    /// of the plate (PartPlate.cpp `store_to_3mf_structure`: the print's
    /// `filament_map`, which the grouping wrote).
    fn filament_extruders(&self, filaments: usize) -> Vec<u32> {
        let mut maps = match &self.plate_facts.nozzles {
            Some(map) => map.extruders.clone(),
            None if self.on_its_one_nozzle() => Vec::new(),
            None => return filament_maps(&self.settings, filaments),
        };
        maps.resize(filaments.max(1), 1);
        maps
    }
}

/// Each filament as it is taken up, by number from 1, the first one too.
fn taken_up(path: &toolpath::Toolpath) -> Vec<u32> {
    let mut sequence: Vec<u32> = Vec::new();
    for step in &path.moves {
        let filament = u32::from(step.filament);
        if step.kind == toolpath::MoveKind::Extrude && sequence.last() != Some(&filament) {
            sequence.push(filament);
        }
    }
    sequence
}

/// The filaments of a G-code file in the order it takes them up, by number
/// from 1 (`filament_change_sequence` of a plate whose nozzles are grouped).
pub fn filament_order(gcode: &[u8]) -> Vec<u32> {
    taken_up(&toolpath::read_toolpath(gcode))
}

/// One plate's part of a sliced file. `copies`: the number and name of
/// each printable copy on the plate, in the plate's order, as
/// [`Sliced::first_layer_objects`] lists them.
pub fn sliced_plate<'a>(slice: &PlateSlice<'a>, copies: &[(u32, String)]) -> SlicedPlate<'a> {
    let settings = &slice.sliced.settings;
    let first = |key: &str| {
        settings
            .texts(key)
            .and_then(<[String]>::first)
            .cloned()
            .unwrap_or_default()
    };
    let flag = |key: &str| first(key) == "1" || first(key) == "true";
    let diameters: Vec<f64> = settings
        .texts("nozzle_diameter")
        .unwrap_or_default()
        .iter()
        .map(|value| value.parse().unwrap_or(0.4))
        .collect();
    let diameters = if diameters.is_empty() {
        vec![0.4]
    } else {
        diameters
    };
    let colours = settings.texts("filament_colour").unwrap_or_default();
    let filaments = colours.len().max(1);
    let maps = slice.sliced.filament_extruders(filaments);
    let notes = notes(slice.gcode);

    // What each filament laid, for objects and for supports.
    let path = toolpath::read_toolpath(slice.gcode);
    let mut for_object = vec![false; filaments + 1];
    let mut for_support = vec![false; filaments + 1];
    for step in &path.moves {
        let at = usize::from(step.filament).min(filaments);
        if step.kind != toolpath::MoveKind::Extrude {
            continue;
        }
        use toolpath::Feature as F;
        match step.feature {
            F::Support | F::SupportInterface | F::SupportTransition => {
                for_support[at] = true;
            }
            F::None | F::Custom | F::PrimeTower | F::Skirt | F::Brim => {}
            _ => for_object[at] = true,
        }
    }
    let mut sequence = taken_up(&path);
    // The nozzle of each filament where they are grouped onto nozzles: the
    // printer finds a filament's nozzle by it.
    let grouped = slice.sliced.printed_nozzles();
    let nozzle_of = |filament: usize| grouped.iter().find(|n| n.filament == filament);
    // The project's first filament alone is no order to keep (GCode.cpp
    // records a change only where there is one); on nozzles that are grouped
    // the reference records the first one too (`_do_export`, beside ";VT").
    // On a printer of one extruder it then records that one again as it is
    // loaded (`set_extruder`: "_do_export already recorded it" is asked on
    // two extruders alone); here it is taken up once, as it is.
    if grouped.is_empty() && sequence.iter().all(|filament| *filament == 1) {
        sequence.clear();
    }
    let nozzle_sequence: Vec<u32> = match grouped.is_empty() {
        true => Vec::new(),
        false => (sequence.iter())
            .map(|filament| nozzle_of(*filament as usize - 1).map_or(0, |n| n.group))
            .collect(),
    };
    // The kind of nozzle on an extruder, from 1, where nothing is grouped.
    // The reference gives every filament the first extruder's, though its
    // `<nozzle>` lines name each toolhead's own.
    let kinds = settings.texts("nozzle_volume_type").unwrap_or_default();
    let kind_of = |extruder: u32| {
        (kinds.get(extruder as usize - 1).or(kinds.first()))
            .and_then(|kind| edge_group::VolumeType::from_name(kind))
            .unwrap_or(edge_group::VolumeType::STANDARD)
            .name()
    };

    let text = |key: &str, at: usize| {
        settings
            .texts(key)
            .and_then(|values| values.get(at).or(values.first()))
            .cloned()
            .unwrap_or_default()
    };
    let mut used = Vec::new();
    for at in 0..filaments {
        let grams = notes.used_g.get(at).copied().unwrap_or(0.0);
        let mm = notes.used_mm.get(at).copied().unwrap_or(0.0);
        if mm <= 0.0 && grams <= 0.0 {
            continue;
        }
        let extruder = maps.get(at).copied().unwrap_or(1).max(1);
        let nozzle = nozzle_of(at);
        used.push(SliceFilament {
            id: at as u32 + 1,
            tray_info_idx: text("filament_ids", at),
            kind: text("filament_type", at),
            colour: text("filament_colour", at),
            used_m: mm / 1000.0,
            used_g: grams,
            group_id: nozzle.map_or(extruder - 1, |n| n.group),
            nozzle_diameter: nozzle.map(|n| n.diameter).unwrap_or(
                diameters
                    .get(extruder as usize - 1)
                    .copied()
                    .unwrap_or(diameters[0]),
            ),
            volume_type: nozzle.map_or(kind_of(extruder), |n| n.kind).into(),
            used_for_object: for_object[at + 1],
            used_for_support: for_support[at + 1],
        });
    }
    let mut nozzles: Vec<SliceNozzle> = Vec::new();
    // Grouped, the nozzles printed from (`get_used_nozzles_in_extruder`).
    let mut diameters = diameters;
    for filament in &used {
        let Some(own) = nozzle_of(filament.id as usize - 1) else {
            continue;
        };
        if nozzles.iter().all(|nozzle| nozzle.id != own.group) {
            nozzles.push(SliceNozzle {
                id: own.group,
                extruder_id: own.extruder as u32 + 1,
                diameter: own.diameter,
                volume_type: own.kind.into(),
            });
        }
    }
    nozzles.sort_by_key(|nozzle| nozzle.id);
    // An extruder that prints none of its own size is given by the first
    // nozzle it does print from.
    for (extruder, size) in diameters.iter_mut().enumerate() {
        let own = |n: &&PrintedNozzle| n.extruder == extruder;
        let mut printed = (sequence.iter())
            .filter_map(|filament| nozzle_of(*filament as usize - 1))
            .filter(own);
        if let Some(first) = printed.next()
            && (first.diameter - *size).abs() >= 0.001
            && printed.all(|n| (n.diameter - *size).abs() >= 0.001)
        {
            *size = first.diameter;
        }
    }
    // Every toolhead the map names, on a printer of several alike
    // (bbs_3mf.cpp: "Build the same list from the reported map").
    if grouped.is_empty() && diameters.len() >= 2 {
        let named: std::collections::BTreeSet<u32> = maps.iter().copied().collect();
        for extruder in named {
            nozzles.push(SliceNozzle {
                id: extruder - 1,
                extruder_id: extruder,
                diameter: diameters
                    .get(extruder as usize - 1)
                    .copied()
                    .unwrap_or(diameters[0]),
                volume_type: kind_of(extruder).into(),
            });
        }
    }
    let extruders = diameters.len();
    let info = SliceInfo {
        extruder_types: per_extruder(
            settings,
            "extruder_type",
            &["Direct Drive", "Bowden"],
            extruders,
        ),
        nozzle_volume_types: per_extruder(
            settings,
            "nozzle_volume_type",
            &[
                "Standard",
                "High Flow",
                "Hybrid",
                "TPU High Flow",
                "TPU285",
                "E3D High Flow",
            ],
            extruders,
        ),
        printer_model_id: slice.printer_model_id.clone().unwrap_or_default(),
        nozzle_diameters: diameters
            .iter()
            .map(|value| format!("{value}"))
            .collect::<Vec<_>>()
            .join(","),
        timelapse_type: first("timelapse_type").parse().unwrap_or(0),
        prediction: slice.seconds.max(0.0) as u64,
        // The print's whole weight (`PrintStatistics::total_weight`): the
        // G-code's total where it writes one, else the filaments' grams
        // added up (a Bambu printer's G-code writes no total line).
        weight: notes
            .total_g
            .or_else(|| Some(notes.used_g.iter().sum()))
            .filter(|grams| *grams != 0.0),
        first_layer_time: slice.first_layer_seconds,
        support_used: slice.sliced.support_used,
        // A Bambu Lab printer's copies are always labelled for skipping
        // (`M624`/`M625`), and the reference says so here
        // (GCode.cpp `_do_export`, `label_object_enabled`); on any other
        // printer it says false, whatever the file has.
        label_object_enabled: settings
            .text("printer_model")
            .filter(|model| !model.is_empty())
            .or(settings.text("printer_settings_id"))
            .is_some_and(|name| name.starts_with("Bambu Lab")),
        support_material_on_wipe_tower: notes.support_on_tower,
        has_filament_switcher: flag("has_filament_switcher"),
        filament_maps: maps.clone(),
        objects: copies.to_vec(),
        filaments: used,
        nozzles,
        sequence,
        nozzle_sequence,
    };

    // The first layer's boxes: each copy's, and the tower's.
    let layer_height = slice.sliced.height_of(0) as f32;
    let mut objects: Vec<ObjectBox> = slice
        .sliced
        .first_layer_objects()
        .into_iter()
        .zip(copies)
        .filter_map(|(first, (id, name))| {
            let first = first?;
            Some(ObjectBox {
                id: *id,
                bbox: first.bbox,
                area: first.area as f32,
                layer_height,
                name: name.clone(),
            })
        })
        .collect();
    if let Some(tower) = slice.sliced.tower.footprint {
        objects.push(ObjectBox {
            // PartPlate's index from 0, past 1000 (Plater.cpp).
            id: slice.plate - 1 + 1000,
            bbox: tower,
            area: 0.0,
            layer_height,
            name: "wipe_tower".into(),
        });
    }
    let boxes = (!objects.is_empty()).then(|| {
        let mut all = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
        for object in &objects {
            all = [
                all[0].min(object.bbox[0]),
                all[1].min(object.bbox[1]),
                all[2].max(object.bbox[2]),
                all[3].max(object.bbox[3]),
            ];
        }
        let filament_ids: Vec<u32> = slice
            .sliced
            .used
            .iter()
            .map(|filament| *filament as u32 - 1)
            .collect();
        let first_extruder = path
            .moves
            .iter()
            .find(|step| step.kind == toolpath::MoveKind::Extrude)
            .map_or(0, |step| u32::from(step.filament).saturating_sub(1));
        PlateBoxes {
            all,
            filament_colours: filament_ids
                .iter()
                .map(|at| text("filament_colour", *at as usize))
                .collect(),
            filament_ids,
            is_seq_print: first("print_sequence") == "by object",
            first_extruder,
            nozzle_diameter: diameters
                .get(maps.get(first_extruder as usize).copied().unwrap_or(1) as usize - 1)
                .copied()
                .unwrap_or(diameters[0]) as f32,
            bed_type: bed_name(&first("curr_bed_type")).to_owned(),
            first_layer_time: slice.first_layer_seconds as f32,
            objects,
        }
    });
    SlicedPlate {
        plate: slice.plate,
        gcode: slice.gcode,
        info,
        boxes,
    }
}

impl Model {
    /// Each copy's number in a sliced file (its `identify_id`), by the
    /// copy's id: what its pick picture is drawn in.
    pub fn copy_numbers(&self) -> Vec<(u64, u32)> {
        let project = self.as_project(None, None);
        let numbers = edge_3mf::identify_numbers(&project);
        let mut out: Vec<(u64, u32)> = self
            .objects()
            .iter()
            .enumerate()
            .flat_map(|(at, object)| {
                let numbers = &numbers;
                object
                    .copies()
                    .iter()
                    .enumerate()
                    .filter_map(move |(copy, placed)| {
                        Some((placed.id(), *numbers.get(&(at, copy))?))
                    })
            })
            .collect();
        out.sort_unstable();
        out
    }

    /// Writes a sliced file of the plates in `slices` to `path`, whole or
    /// not at all: the project's settings as [`Model::save`] writes them
    /// (`saving`), its plates, and each plate's G-code with what goes
    /// with it. `plate`: the plate exported, or none for every plate
    /// sliced. `pictures`: each plate's, by number, drawn by the caller.
    /// Without `prices` it does not say what the filament and the printer's
    /// time cost (CostOverrides.cpp `strip_prices`).
    pub fn save_sliced(
        &self,
        path: &Path,
        saving: &Saving,
        slices: &[PlateSlice<'_>],
        plate: Option<u32>,
        pictures: BTreeMap<u32, Pictures>,
        prices: bool,
    ) -> Result<Saved, Failure> {
        let (mut text, settings) = self.saving_text(saving)?;
        let mut written = settings.clone();
        // Where every plate's flush went into its prime tower, on a printer
        // whose firmware would flush by the file's volumes as well
        // (Plater.cpp `export_3mf`).
        if !slices.is_empty()
            && slices.iter().all(|slice| slice.sliced.flushes_zeroed)
            && let Some(settings) = &mut written
        {
            edge_3mf::zero_flush_volumes(settings);
            text = Some(edge_3mf::settings_text(settings));
        }
        let mut inside = self.inside.as_deref().cloned();
        if !prices {
            if let Some(settings) = &mut written {
                without_prices(settings);
                text = Some(edge_3mf::settings_text(settings));
            }
            if inside.is_none() && saving.presets() {
                inside = Some(self.inside_presets().0);
            }
            for preset in inside.iter_mut().flatten() {
                if matches!(preset.kind, Kind::Filament | Kind::Machine) {
                    without_prices(&mut preset.own);
                }
            }
        }
        let project = self.as_project(None, settings.as_ref());
        let identify = edge_3mf::identify_numbers(&project);
        let filaments = settings
            .as_ref()
            .and_then(|settings| settings.texts("filament_colour").map(<[String]>::len))
            .unwrap_or(1);
        // The printable copies of each plate, in its order, as the slice
        // has them.
        let copies_of = |id: u32| -> Vec<(u32, String)> {
            let refs: Vec<edge_3mf::InstanceRef> = match project.plates.iter().find(|p| p.id == id)
            {
                Some(plate) => plate.instances.clone(),
                None => (project.objects.iter().enumerate())
                    .flat_map(|(object, o)| {
                        (0..o.instances.len())
                            .map(move |instance| edge_3mf::InstanceRef { object, instance })
                    })
                    .collect(),
            };
            refs.iter()
                .filter_map(|at| {
                    let object = project.objects.get(at.object)?;
                    let copy = object.instances.get(at.instance)?;
                    let printed = object.parts.iter().any(|part| {
                        part.kind == edge_3mf::PartKind::Normal && !part.mesh.triangles.is_empty()
                    });
                    (copy.printable && printed).then(|| {
                        (
                            identify
                                .get(&(at.object, at.instance))
                                .copied()
                                .unwrap_or(0),
                            object.name.clone().unwrap_or_default(),
                        )
                    })
                })
                .collect()
        };
        let plates: Vec<SlicedPlate<'_>> = slices
            .iter()
            .map(|slice| sliced_plate(slice, &copies_of(slice.plate)))
            .collect();
        let maps = slices
            .first()
            .map(|slice| filament_maps(&slice.sliced.settings, filaments))
            .unwrap_or_default();
        let file = SlicedFile {
            plate,
            plates,
            pictures,
            filament_maps: maps,
        };
        let save = edge_3mf::Save {
            project: &project,
            settings: text,
            presets: saving.presets(),
            inside: inside.as_deref(),
            filaments,
            pricing: self.pricing.as_deref(),
        };
        let written = edge_3mf::write_sliced(&save, &file, path)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(Saved {
            bytes: written.bytes,
            entries: written.entries,
        })
    }
}

/// Takes what a filament and an hour of the printer cost out of settings
/// about to leave this computer, and out of what they say is changed: a file
/// opened again then has the preset's own, not one that was set to nothing
/// (CostOverrides.cpp `strip_prices`).
fn without_prices(settings: &mut Settings) {
    const KEYS: [&str; 2] = ["filament_cost", "time_cost"];
    const CHANGED: &str = "different_settings_to_system";
    if !(settings.iter()).any(|(key, _)| KEYS.contains(&key) || key == CHANGED) {
        return;
    }
    let mut left = Settings::default();
    for (key, value) in settings.iter().filter(|(key, _)| !KEYS.contains(key)) {
        let value = match value {
            edge_config::Value::Many(groups) if key == CHANGED => {
                let without = |group: &String| {
                    (group.split(';').filter(|key| !KEYS.contains(&key.trim())))
                        .collect::<Vec<_>>()
                        .join(";")
                };
                edge_config::Value::Many(groups.iter().map(without).collect())
            }
            value => value.clone(),
        };
        left.insert(key, value);
    }
    *settings = left;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_things_cost_is_taken_out_and_no_longer_said_to_be_changed() {
        let mut own = settings(&[
            ("filament_cost", &["20", "30"]),
            ("filament_type", &["PLA", "PETG"]),
            (
                "different_settings_to_system",
                &[
                    "wall_loops",
                    "filament_cost;fan_max_speed",
                    "filament_cost",
                    "time_cost",
                ],
            ),
        ]);
        own.insert("time_cost", edge_config::Value::One("3".into()));
        without_prices(&mut own);
        assert_eq!(
            own,
            settings(&[
                ("filament_type", &["PLA", "PETG"]),
                (
                    "different_settings_to_system",
                    &["wall_loops", "fan_max_speed", "", ""]
                ),
            ])
        );
    }

    fn settings(pairs: &[(&str, &[&str])]) -> Settings {
        let mut settings = Settings::default();
        for (key, values) in pairs {
            settings.insert(
                *key,
                edge_config::Value::Many(values.iter().map(|v| (*v).to_owned()).collect()),
            );
        }
        settings
    }

    #[test]
    fn a_printer_of_toolheads_alike_prints_each_filament_from_its_own() {
        // The reference's slice_info of mcbrim_test.3mf on a Snapmaker U1.
        let u1 = settings(&[
            ("nozzle_diameter", &["0.4", "0.4", "0.4", "0.4"]),
            ("filament_map", &["1", "1", "1", "1", "1", "1", "1"]),
        ]);
        assert_eq!(filament_maps(&u1, 7), [1, 2, 3, 4, 1, 2, 3]);
        let one = settings(&[("nozzle_diameter", &["0.4"]), ("filament_map", &["1", "1"])]);
        assert_eq!(filament_maps(&one, 2), [1, 1]);
        let mixed = settings(&[
            ("nozzle_diameter", &["0.4", "0.4"]),
            (
                "extruder_variant_list",
                &["Direct Drive Standard", "Bowden Standard"],
            ),
            ("filament_map", &["1", "2"]),
        ]);
        assert_eq!(filament_maps(&mixed, 2), [1, 2]);
    }

    #[test]
    fn the_gcode_notes_are_read() {
        let gcode = b"; HEADER_BLOCK_START\n; support_material_on_wipe_tower: 1\n; HEADER_BLOCK_END\nG1 X1\n; filament used [mm] = 0.00, 667.41\n; filament used [g] = 0.00, 2.20\n; total filament used [g] = 2.20\n";
        let read = notes(gcode);
        assert_eq!(read.used_mm, [0.0, 667.41]);
        assert_eq!(read.used_g, [0.0, 2.2]);
        assert_eq!(read.total_g, Some(2.2));
        assert!(read.support_on_tower);
    }
}
