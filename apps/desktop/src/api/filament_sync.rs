//! "Sync Filament Information" (Plater.cpp `Sidebar::show_sync_dialog`,
//! `apply_machine_filament_sync`): the project's filaments take the types and
//! colours of what a Snapmaker U1 has in its toolheads. Two ways, as in the
//! reference's dialog: "Match Mapping" gives each filament of the project the
//! toolhead nearest to it, "Direct Override" makes the toolheads the
//! project's filaments, in their order.
//!
//! What a toolhead holds becomes a preset by FilamentSyncMatch.cpp's rules:
//! the one of its name, else its vendor's of that type nearest in colour,
//! else the "Generic" one of the type. **Differs**: the reference then makes
//! a preset of the person's own for another vendor's spool that found only
//! the Generic one; here it prints with the Generic one, and nothing is added
//! to the person's presets unasked.

use std::collections::BTreeMap;

use edge_config::Kind;
use edge_engine::{Bed, FlushBasis, Model};
use serde_json::{Value, json};

use super::filaments::FilamentChoices;
use super::i18n::tr;
use super::{Choices, Session, lock, needed};
use crate::hosts::{Toolhead, creality::may_have_cfs};

/// Said of a project that isn't on presets.
pub(super) const OWN_SETTINGS: &str =
    "The project is sliced with its own settings: choose a printer preset for it first, then sync.";

/// A filament preset the printer can print with, as the match goes by it.
pub(super) struct Candidate {
    pub(super) name: String,
    vendor: String,
    pub(super) kind: String,
    colour: String,
    pub(super) system: bool,
    /// Its filament's id ("GFA00"), the same for every printer.
    pub(super) id: String,
    /// The preset's own ("GFSA00"), which older versions wrote for it.
    pub(super) setting_id: String,
    /// Made from no other preset (`get_preset_base`).
    pub(super) root: bool,
}

pub(super) fn same(a: &str, b: &str) -> bool {
    a.trim().eq_ignore_ascii_case(b.trim())
}

/// A preset's name without the printer it is for.
pub(super) fn base_name(name: &str) -> &str {
    name.split('@').next().unwrap_or_default().trim()
}

/// Red, green and blue of `#RRGGBB` or `RRGGBBAA`.
pub(super) fn rgb(text: &str) -> Option<[u8; 3]> {
    let hex = text.trim();
    let hex = hex.strip_prefix('#').unwrap_or(hex);
    if !matches!(hex.len(), 6 | 8) || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let byte = |at: usize| u8::from_str_radix(&hex[at..at + 2], 16).ok();
    Some([byte(0)?, byte(2)?, byte(4)?])
}

/// What a toolhead's filament is called (SSWCP.cpp `update_machine_filament_info`).
fn name_of(head: &Toolhead) -> String {
    let (vendor, kind, sub) = (&head.vendor, &head.filament_type, &head.sub_type);
    let name = match sub.as_str() {
        "Support" => format!("{vendor} Support For {kind}"),
        "" | "NONE" => format!("{vendor} {kind}"),
        sub => format!("{vendor} {kind} {sub}"),
    };
    name.trim().to_owned()
}

fn empty(head: &Toolhead) -> bool {
    !head.loaded || matches!(head.filament_type.as_str(), "" | "NONE")
}

/// The preset for what a toolhead holds.
fn preset_for(candidates: &[Candidate], head: &Toolhead) -> Option<String> {
    let name = name_of(head);
    match_preset(
        candidates,
        &name,
        &head.filament_type,
        &head.vendor,
        &head.color,
    )
}

/// The words of a name before its "@", in small letters (`name_words`).
fn words_of(name: &str) -> Vec<String> {
    (base_name(name).split(|c: char| !c.is_ascii_alphanumeric()))
        .filter(|word| !word.is_empty())
        .map(str::to_ascii_lowercase)
        .collect()
}

/// The preset for a slot of a Creality CFS, which gives the filament's whole
/// name ("Hyper PLA") beside its vendor (CrealityPrintModel.hpp
/// `match_filament_preset_ref`): its own type's first, else the type it is a
/// kind of. The reference takes PCTG for PC at once, though it has presets
/// for PCTG.
fn cfs_preset_for(candidates: &[Candidate], head: &Toolhead) -> Option<String> {
    const BASES: [&str; 10] = [
        "PETG", "PET", "PLA", "ABS", "ASA", "TPU", "PC", "PA", "PVA", "HIPS",
    ];
    let kind = head.filament_type.as_str();
    let base = (BASES.into_iter()).find(|base| kind.starts_with(base));
    let (brand, vendor) = (head.sub_type.to_lowercase(), head.vendor.to_lowercase());
    let of_kind = |kind: &str| {
        let mut spool = vec!["generic".to_owned()];
        for text in [&head.sub_type, &head.vendor, kind] {
            spool.extend(words_of(text));
        }
        let score = |one: &Candidate| {
            let name = one.name.to_lowercase();
            let mut score = 0;
            if !brand.is_empty() && name.contains(&brand) {
                score += 20;
            }
            if !vendor.is_empty() && (same(&one.vendor, &vendor) || name.contains(&vendor)) {
                score += 10;
            }
            let more = words_of(&one.name);
            let more = more.iter().filter(|word| !spool.contains(word)).count();
            (score > 0).then(|| score - 5 * more as i32)
        };
        (candidates.iter().filter(|one| same(&one.kind, kind)))
            .filter_map(|one| Some((-score(one)?, !one.system, &one.name)))
            .min()
            .map(|(_, _, name)| name.clone())
    };
    of_kind(kind).or_else(|| of_kind(base.filter(|base| *base != kind)?))
}

/// The preset of a spool's name, else its vendor's of that type nearest in
/// colour, else the "Generic" one of the type (FilamentSyncMatch.cpp
/// `match_preset`).
pub(super) fn match_preset(
    candidates: &[Candidate],
    name: &str,
    kind: &str,
    vendor: &str,
    colour: &str,
) -> Option<String> {
    let named = |system: bool| {
        (candidates.iter()).find(|one| one.system == system && same(base_name(&one.name), name))
    };
    if let Some(found) = named(true).or_else(|| named(false)) {
        return Some(found.name.clone());
    }
    let stock = |vendor: &str| {
        ["", "generic", "snapmaker", "none"].contains(&vendor.trim().to_lowercase().as_str())
    };
    if let Some(colour) = rgb(colour).filter(|_| !vendor.trim().is_empty()) {
        let away = |one: &&Candidate| -> i32 {
            let its = rgb(&one.colour).unwrap_or_default();
            (0..3)
                .map(|at| (i32::from(its[at]) - i32::from(colour[at])).pow(2))
                .sum()
        };
        let nearest = (candidates.iter())
            .filter(|one| same(&one.vendor, vendor) && same(&one.kind, kind))
            // Of a vendor whose name says nothing, only its own presets, not
            // the person's made from them.
            .filter(|one| one.system || !stock(&one.vendor))
            .min_by_key(away);
        if let Some(found) = nearest {
            return Some(found.name.clone());
        }
    }
    let generic = format!("Generic {kind}");
    (candidates.iter())
        .find(|one| one.system && same(&one.kind, kind) && same(base_name(&one.name), &generic))
        .map(|one| one.name.clone())
}

fn lab(colour: [u8; 3]) -> [f64; 3] {
    let [r, g, b] = colour.map(|value| {
        let value = f64::from(value) / 255.0;
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    });
    let of = |x: f64| {
        let small = 6.0_f64 / 29.0;
        if x > small.powi(3) {
            x.cbrt()
        } else {
            x / (3.0 * small * small) + 4.0 / 29.0
        }
    };
    let x = of((0.4124564 * r + 0.3575761 * g + 0.1804375 * b) / 0.95047);
    let y = of(0.2126729 * r + 0.7151522 * g + 0.0721750 * b);
    let z = of((0.0193339 * r + 0.1191920 * g + 0.9503041 * b) / 1.08883);
    [116.0 * y - 16.0, 500.0 * (x - y), 200.0 * (y - z)]
}

/// How far apart two colours look (CIEDE2000, ColorSpaceConvert.cpp `DeltaE00`).
fn apart(one: [u8; 3], other: [u8; 3]) -> f64 {
    let ([l1, a1, b1], [l2, a2, b2]) = (lab(one), lab(other));
    let seventh = |c: f64| (c.powi(7) / (c.powi(7) + 25_f64.powi(7))).sqrt();
    let grey = 0.5 * (1.0 - seventh((a1.hypot(b1) + a2.hypot(b2)) / 2.0));
    let (a1, a2) = (a1 * (1.0 + grey), a2 * (1.0 + grey));
    let (c1, c2) = (a1.hypot(b1), a2.hypot(b2));
    let hue = |a: f64, b: f64| match a == 0.0 && b == 0.0 {
        true => 0.0,
        false => b.atan2(a).to_degrees().rem_euclid(360.0),
    };
    let (h1, h2) = (hue(a1, b1), hue(a2, b2));
    let colourless = c1 * c2 == 0.0;
    let turn = match h2 - h1 {
        _ if colourless => 0.0,
        turn if turn > 180.0 => turn - 360.0,
        turn if turn < -180.0 => turn + 360.0,
        turn => turn,
    };
    let h = match h1 + h2 {
        sum if colourless => sum,
        sum if (h1 - h2).abs() <= 180.0 => sum / 2.0,
        sum if sum < 360.0 => (sum + 360.0) / 2.0,
        sum => (sum - 360.0) / 2.0,
    };
    let (l, c) = ((l1 + l2) / 2.0, (c1 + c2) / 2.0);
    let cos = |degrees: f64| degrees.to_radians().cos();
    let t = 1.0 - 0.17 * cos(h - 30.0) + 0.24 * cos(2.0 * h) + 0.32 * cos(3.0 * h + 6.0)
        - 0.20 * cos(4.0 * h - 63.0);
    let off = (l - 50.0).powi(2);
    let light = (l2 - l1) / (1.0 + 0.015 * off / (20.0 + off).sqrt());
    let chroma = (c2 - c1) / (1.0 + 0.045 * c);
    let hues = 2.0 * (c1 * c2).sqrt() * (turn / 2.0).to_radians().sin() / (1.0 + 0.015 * c * t);
    let twist = 60.0 * (-((h - 275.0) / 25.0).powi(2)).exp();
    let turned = -2.0 * seventh(c) * twist.to_radians().sin();
    (light.powi(2) + chroma.powi(2) + hues.powi(2) + turned * chroma * hues).sqrt()
}

/// The toolhead for each filament, by its type and colour: the nearest colour
/// of its type, else the nearest of all (FilamentSyncAlgorithm.cpp
/// `compute_color_match`).
fn matched(filaments: &[(String, String)], heads: &[Toolhead]) -> Vec<Option<usize>> {
    let of = |colour: &str| rgb(colour).unwrap_or_default();
    (filaments.iter())
        .map(|(kind, colour)| {
            let nearest = |alike: bool| {
                (heads.iter())
                    .filter(|head| !empty(head) && (!alike || head.filament_type == *kind))
                    .map(|head| (apart(of(colour), of(&head.color)), head.index))
                    .min_by(|a, b| a.0.total_cmp(&b.0))
            };
            nearest(true)
                .or_else(|| nearest(false))
                .map(|found| found.1)
        })
        .collect()
}

/// What the dialog's "Sync Now" asks for: the preset (none: as it is) and the
/// colour (none: as it is, or the next one of a new filament) of each
/// filament, from the first; and whether they are all there
/// are ("Direct Override"), what printed in one that is no more going to the
/// ones there are in turn and the mixed filaments going.
pub(super) struct Asked {
    filaments: Vec<(Option<String>, Option<String>)>,
    /// The colours of each that has several, where they are told; none for
    /// one that keeps its own.
    several: Option<Vec<Option<Vec<String>>>>,
    whole: bool,
    /// The mixed filaments stay, but for those of filaments that go.
    keep_mixes: bool,
}

impl Asked {
    pub(super) fn of(args: &Value, count: usize) -> Result<Self, String> {
        let whole = args["override"] == true;
        let list = args["filaments"]
            .as_array()
            .ok_or("filaments: a list is needed")?;
        let mut filaments = Vec::with_capacity(list.len());
        let mut several = Vec::with_capacity(list.len());
        for one in list {
            let colour = needed(one, "colour")?;
            if rgb(colour).is_none() {
                return Err(format!("{colour}: not a colour"));
            }
            filaments.push((
                one["preset"].as_str().map(str::to_owned),
                Some(colour.to_owned()),
            ));
            let own: Vec<String> = (one["colours"].as_array().into_iter().flatten())
                .filter_map(|colour| colour.as_str().map(str::to_owned))
                .collect();
            if let Some(odd) = own.iter().find(|colour| rgb(colour).is_none()) {
                return Err(format!("{odd}: not a colour"));
            }
            several.push(Some(own));
        }
        // The list never gets empty, nor shorter than the project's where
        // each filament has its toolhead.
        if filaments.is_empty() || (!whole && filaments.len() < count) {
            return Err("filaments: one for each filament is needed".into());
        }
        if filaments.len() > 64 {
            return Err("A project has 64 filaments at the most.".into());
        }
        Ok(Self {
            filaments,
            several: args["ams"].is_object().then_some(several),
            whole,
            keep_mixes: args["ams"].is_object(),
        })
    }

    /// `count` filaments, of which those taken (from 0, with a preset and a
    /// colour) take after a spool and the others stay as they are; those the
    /// project has not yet are new ([`super::multiace_sync`]).
    pub(super) fn some(count: usize, taken: Vec<(usize, Option<String>, Option<String>)>) -> Self {
        let mut filaments = vec![(None, None); count];
        let mut several = vec![None; count];
        for (at, preset, colour) in taken {
            several[at] = colour.is_some().then(Vec::new);
            filaments[at] = (preset, colour);
        }
        Self {
            filaments,
            several: Some(several),
            whole: true,
            keep_mixes: true,
        }
    }

    pub(super) fn count(&self) -> usize {
        self.filaments.len()
    }

    /// The choices with these filaments: what flushing volumes go by.
    pub(super) fn chosen(&self, choices: &Choices) -> Choices {
        let mut chosen = choices.clone();
        for (at, (preset, _)) in self.filaments.iter().enumerate() {
            let Some(last) = chosen.filaments.last().cloned() else {
                break;
            };
            if at >= chosen.filaments.len() {
                chosen.filaments.push(last);
            }
            if let Some(preset) = preset {
                chosen.filaments[at].clone_from(preset);
            }
        }
        chosen.filaments.truncate(self.count().max(1));
        chosen
    }

    /// Makes the list so; `next` gives the colour of a new filament that is
    /// told none. Answers what each filament's number is after it.
    pub(super) fn apply(
        &self,
        model: &mut Model,
        wanted: &mut FilamentChoices,
        bed: Option<&Bed>,
        basis: &FlushBasis,
        volumes: bool,
        mut next: impl FnMut() -> String,
    ) -> Result<Vec<usize>, String> {
        let failed = |error: edge_engine::Failure| error.to_string();
        let count = model.filament_count();
        let numbers = model.renumbered_by_adding().len();
        let mut now: Vec<usize> = (1..=numbers).collect();
        let mut after = |table: &[usize]| {
            for number in now.iter_mut().filter(|number| **number > 0) {
                *number = table.get(*number - 1).copied().unwrap_or(0);
            }
        };
        if self.whole && !self.keep_mixes && !model.mixed().is_empty() {
            let table = model.renumbered_by_mixing(&[]);
            model.set_mixed(bed, Vec::new()).map_err(failed)?;
            after(&table);
        }
        for gone in (self.count() + 1..=count).rev() {
            let into = Some((gone - 1) % self.count() + 1);
            let table = model.renumbered_by_removing(gone, into);
            model.remove_filament(bed, gone, into).map_err(failed)?;
            after(&table);
        }
        for (_, colour) in self.filaments.iter().skip(count) {
            let table = model.renumbered_by_adding();
            let colour = colour.clone().unwrap_or_else(&mut next);
            model.add_filament(bed, &colour, basis).map_err(failed)?;
            after(&table);
        }
        for (at, (preset, colour)) in self.filaments.iter().enumerate().take(count) {
            // Another preset flushes otherwise, in the colour it has too.
            let own = || (preset.as_ref()).map(|_| model.filament_colours()[at].clone());
            let Some(colour) = &colour.clone().or_else(own) else {
                continue;
            };
            model
                .set_filament_colour(bed, at + 1, colour, volumes.then_some(basis))
                .map_err(failed)?;
        }
        for (at, colours) in self.several.iter().flatten().enumerate() {
            if let Some(colours) = colours {
                model
                    .set_filament_multi_colours(at + 1, colours)
                    .map_err(failed)?;
            }
        }
        wanted.over.resize_with(self.count(), BTreeMap::new);
        let last = wanted.presets.last().cloned().unwrap_or_default();
        wanted.presets.resize(self.count(), last);
        for (at, (preset, _)) in self.filaments.iter().enumerate() {
            // What was set over another preset is not for this one.
            if let Some(preset) = preset.as_ref().filter(|own| **own != wanted.presets[at]) {
                wanted.presets[at].clone_from(preset);
                wanted.over[at].clear();
            }
        }
        Ok(now)
    }
}

impl Session {
    /// The filament presets that go with the project's printer.
    pub(super) fn candidates(&self, choices: &Choices) -> Result<Vec<Candidate>, String> {
        let (Some(vendor), Some(machine)) = (&choices.vendor, &choices.machine) else {
            return Ok(Vec::new());
        };
        let shelf = self.shelf(vendor)?;
        let base = self.system_printer(machine);
        let mut found: Vec<Candidate> = (shelf.filaments_for(&base).into_iter())
            .map(|name| {
                let own = shelf.resolve(Kind::Filament, name).ok();
                let first = |key: &str| {
                    (own.as_ref())
                        .and_then(|own| own.texts(key)?.first().cloned())
                        .unwrap_or_default()
                };
                let one = |key: &str| {
                    let text = own.as_ref().and_then(|own| own.text(key));
                    text.unwrap_or_default().to_owned()
                };
                Candidate {
                    name: name.to_owned(),
                    vendor: shelf.filament_vendor(name).unwrap_or_default().to_owned(),
                    kind: shelf.filament_type(name).unwrap_or_default().to_owned(),
                    colour: first("default_filament_colour"),
                    system: true,
                    id: one("filament_id"),
                    setting_id: one("setting_id"),
                    root: true,
                }
            })
            .collect();
        let users = self.users();
        for name in self.offered(&shelf, machine).user_filaments {
            let own = self.resolve_named(&shelf, Kind::Filament, &name).ok();
            let first = |key: &str| {
                (own.as_ref())
                    .and_then(|own| own.texts(key)?.first().cloned())
                    .unwrap_or_default()
            };
            found.push(Candidate {
                vendor: first("filament_vendor"),
                kind: first("filament_type"),
                colour: first("default_filament_colour"),
                system: false,
                id: (own.as_ref())
                    .and_then(|own| own.text("filament_id"))
                    .unwrap_or_default()
                    .to_owned(),
                setting_id: String::new(),
                root: (users.get(Kind::Filament, &name))
                    .and_then(|user| user.own.text("inherits"))
                    .is_none_or(str::is_empty),
                name,
            });
        }
        Ok(found)
    }

    /// `filament_sync`: what the toolheads of the project's printer hold and
    /// how the project's filaments would go with it:
    /// `{ printer, toolheads [{ index, name, type, colour, empty, preset }],
    /// filaments [{ type, colour }], mapping [toolhead or null], mixes }`, or
    /// `{ problem }` where there is nothing to take.
    pub(super) fn filament_sync(&self, args: &Value) -> Result<Value, String> {
        let problem = |text: &str| Ok(json!({ "problem": tr(text) }));
        let stage = self.stage_of(args)?;
        let choices = {
            let state = lock(&self.state);
            state.projects[state.target(args)?].choices.clone()
        };
        // The filaments of such a project are its file's, not presets: only
        // the colours would change, and a PETG print as the PLA there was.
        if !choices.from_presets {
            return problem(OWN_SETTINGS);
        }
        // The device picked in Device, or the one named.
        let (_, chosen) = self.target(args)?;
        if chosen.connection.print_host.trim().is_empty() {
            if may_have_cfs(&chosen.connection.printer_model) {
                return problem(
                    "This printer has no address yet. Add one in its connection settings, then sync again.",
                );
            }
            return problem(
                "No printer is connected. Please connect your U1 from the Device page before syncing.",
            );
        }
        let host = self.host(args)?;
        let creality = chosen.connection.host_type == "crealityprint";
        let Some(heads) = host.toolheads() else {
            return problem(
                "The connected printer is not U1. Unable to sync filament information. Please switch to U1 and try again.",
            );
        };
        let heads = heads?;
        // Plater.cpp `show_cfs_sync_dialog`.
        if creality && heads.is_empty() {
            return problem(
                "The printer reports no CFS attached. Load the filaments, then sync again.",
            );
        }
        if creality && heads.iter().all(empty) {
            return problem(
                "The CFS reports no loaded slots. Load the filaments, then sync again.",
            );
        }
        if heads.iter().all(empty) {
            return problem(
                "No filaments detected on the printer. Please preload the filaments before syncing.",
            );
        }
        let file = stage.file.as_deref();
        let count = file.map_or_else(
            || Model::new().filament_count(),
            |file| file.model.filament_count(),
        );
        let settled = self.sliced_with(&choices, file);
        let of = |key: &str, at: usize| {
            (settled.as_ref())
                .and_then(|own| own.texts(key)?.get(at).cloned())
                .unwrap_or_default()
        };
        let filaments: Vec<(String, String)> = (0..count)
            .map(|at| (of("filament_type", at), of("filament_colour", at)))
            .collect();
        let candidates = self.candidates(&choices)?;
        let toolheads: Vec<Value> = (heads.iter())
            .map(|head| {
                let empty = empty(head);
                let name = match creality && !head.sub_type.is_empty() {
                    true => head.sub_type.clone(),
                    false => name_of(head),
                };
                let preset = match creality {
                    true => cfs_preset_for(&candidates, head),
                    false => preset_for(&candidates, head),
                };
                json!({
                    "index": head.index,
                    "name": if empty { String::new() } else { name },
                    "type": head.filament_type,
                    "colour": rgb(&head.color).map(|[r, g, b]| format!("#{r:02X}{g:02X}{b:02X}")).unwrap_or_else(|| "#FFFFFF".into()),
                    "empty": empty,
                    "preset": preset.filter(|_| !empty),
                })
            })
            .collect();
        Ok(json!({
            "printer": chosen.name,
            "toolheads": toolheads,
            "filaments": (filaments.iter()).map(|(kind, colour)| json!({ "type": kind, "colour": colour })).collect::<Vec<_>>(),
            "mapping": matched(&filaments, &heads),
            // Without a model the toolheads are taken as they are.
            "bare": file.is_none_or(|file| file.model.objects().is_empty()),
            "mixes": file.is_some_and(|file| !file.model.mixed().is_empty()),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn head(vendor: &str, kind: &str, sub: &str, colour: &str) -> Toolhead {
        Toolhead {
            index: 0,
            filament_type: kind.into(),
            sub_type: sub.into(),
            vendor: vendor.into(),
            color: colour.into(),
            loaded: true,
            ..Toolhead::default()
        }
    }

    #[test]
    fn a_spool_takes_the_preset_of_its_name_its_maker_or_its_type() {
        let preset = |name: &str, vendor: &str, colour: &str, system: bool| Candidate {
            name: name.into(),
            vendor: vendor.into(),
            kind: "PLA".into(),
            colour: colour.into(),
            system,
            id: String::new(),
            setting_id: String::new(),
            root: true,
        };
        let presets = [
            preset("My PLA @U1", "Snapmaker", "#FF0000", false),
            preset("Generic PLA @U1", "Generic", "", true),
            preset("Snapmaker PLA Matte @U1", "Snapmaker", "#FFFFFF", true),
            preset("Polymaker Red @U1", "Polymaker", "#E00000", true),
            preset("Polymaker Blue @U1", "Polymaker", "#0000E0", true),
        ];
        let of = |head: Toolhead| preset_for(&presets, &head);
        let named = |name: &str| Some(name.to_owned());
        assert_eq!(
            of(head("Snapmaker", "PLA", "Matte", "#FF0000")),
            named("Snapmaker PLA Matte @U1")
        );
        assert_eq!(
            of(head("Polymaker", "PLA", "NONE", "#0000FF")),
            named("Polymaker Blue @U1")
        );
        assert_eq!(
            of(head("eSun", "PLA", "", "#0000FF")),
            named("Generic PLA @U1")
        );
        assert_eq!(of(head("eSun", "ABS", "", "#0000FF")), None);
        assert_eq!(
            name_of(&head("Snapmaker", "PLA", "Support", "")),
            "Snapmaker Support For PLA"
        );
    }

    #[test]
    fn colours_are_as_far_apart_as_they_look() {
        // Red and blue, and two greys, by CIEDE2000.
        assert!((apart([255, 0, 0], [0, 0, 255]) - 52.88).abs() < 0.05);
        assert_eq!(apart([90, 90, 90], [90, 90, 90]), 0.0);
        let heads: Vec<Toolhead> = [("PLA", "#0000FF"), ("PETG", "#FF0000"), ("PLA", "#101010")]
            .iter()
            .enumerate()
            .map(|(index, (kind, colour))| Toolhead {
                index,
                ..head("", kind, "", colour)
            })
            .collect();
        let project = [("PLA", "#EE0000"), ("ABS", "#EE0000")]
            .map(|(kind, colour)| (kind.to_owned(), colour.to_owned()));
        let found = matched(&project, &heads);
        // Its own type first, whatever the colour; no such type: the colour.
        assert!(matches!(found[0], Some(0 | 2)));
        assert_eq!(found[1], Some(1));
    }
}
