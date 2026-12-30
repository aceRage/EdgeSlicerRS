//! "Read from multiACE" (Plater.cpp `Sidebar::show_multiace_sync_dialog`,
//! GUI/MultiAceSyncDialog.cpp): the project's filaments take after the spools
//! loaded on the multiACE of a Snapmaker U1, by tool number: T4, the first
//! slot of the first unit, is filament 5. There is no matching by colour, as
//! the number already says which filament a spool is; the dialog's table shows
//! what each comes to. Nothing on the printer changes, and nothing in the
//! project before its OK.
//!
//! **Differs**: the reference refuses to change the number of filaments of a
//! project with mixed ones, whose numbers it would leave on others; here
//! those are numbered anew, as wherever filaments are added.

use edge_engine::Model;
use serde_json::{Value, json};

use super::filament_sync::{Asked, Candidate, OWN_SETTINGS, match_preset, rgb};
use super::i18n::tr;
use super::print_host::has_virtual_tools;
use super::{Session, lock};
use crate::hosts::multiace::loadout::{self, Loadout, Source, Tool};
use crate::hosts::multiace::origin_of;

/// The dialog, and the step of the history it makes.
pub(super) const TITLE: &str = "Read from multiACE";

/// The addresses offered, best first (`address_candidates`): the one typed
/// last with the port it was given, then the hosts of the printers known,
/// which are Moonraker's and so without theirs. No cloud's, none twice.
pub(super) fn addresses(typed: &str, known: impl IntoIterator<Item = String>) -> Vec<String> {
    let bare = |address: &str| {
        let origin = origin_of(address)?;
        let (_, host) = origin.split_once("://")?;
        let end = match host.rfind(']') {
            Some(end) => end + 1,
            None => host.find(':').unwrap_or(host.len()),
        };
        Some(host[..end].to_owned())
    };
    let typed = origin_of(typed).map(|origin| match origin.strip_prefix("http://") {
        Some(host) => host.to_owned(),
        None => origin,
    });
    let mut found: Vec<String> = Vec::new();
    for one in (typed.into_iter()).chain(known.into_iter().filter_map(|one| bare(&one))) {
        if !loadout::is_cloud(&one) && !found.iter().any(|had| had.eq_ignore_ascii_case(&one)) {
            found.push(one);
        }
    }
    found
}

/// The preset for a spool (`match_slot_preset`): by its brand, material and
/// kind, then without the kind; "Generic" without a brand.
fn preset_for(candidates: &[Candidate], tool: &Tool) -> Option<String> {
    if tool.material.is_empty() {
        return None;
    }
    let brand = match tool.brand.as_str() {
        "" => "Generic",
        brand => brand,
    };
    let plain = format!("{brand} {}", tool.material);
    let find =
        |name: &str| match_preset(candidates, name, &tool.material, &tool.brand, &tool.colour);
    let usual = ["", "basic", "standard"].contains(&tool.subtype.to_lowercase().as_str());
    (!usual)
        .then(|| find(&format!("{plain} {}", tool.subtype)))
        .flatten()
        .or_else(|| find(&plain))
}

/// `where_text`: what the printer's own page calls it.
pub(super) fn place(at: usize, base: usize) -> String {
    let number = |text: String, value: usize| text.replacen("%d", &(value + base).to_string(), 1);
    match loadout::slot_of(at) {
        None => number(tr("Head %d"), at),
        Some((unit, slot)) => number(number(tr("MMU %d, slot %d"), unit), slot),
    }
}

/// `source_text`: how the spool is known, or why there is none.
fn standing(at: usize, tool: &Tool) -> String {
    tr(match tool.source {
        Some(Source::Rfid) => "RFID tag",
        Some(Source::Override) => "set on the printer",
        Some(Source::Known) => "known to multiACE",
        Some(Source::HandFed) => "hand-fed head",
        Some(Source::Derived) => "hint: earlier print",
        None if tool.empty => "empty",
        // The reference calls a head that is fed by hand, of a spool the
        // printer does not name, fed by multiACE.
        None if at < loadout::HEADS && !tool.own => "fed by multiACE, kept as in the project",
        None => "nothing known, kept as in the project",
    })
}

/// What is said over the table (`read`), and what was not understood.
fn notes(all: &Loadout) -> Vec<String> {
    let hints = all.tools.iter().any(Tool::hint);
    let mut said = Vec::new();
    if hints {
        said.push(tr(
            "Hints are labels kept from an earlier print, not read from the spool. Tick one to use it anyway.",
        ));
    } else if !all.tools.iter().any(Tool::reliable) {
        said.push(tr(
            "multiACE reports no loaded spools. Load or label the spools on the printer, then read again.",
        ));
    }
    if !all.state_read {
        said.push(tr(
            "multiACE did not send its full state, so no hints are shown.",
        ));
    }
    said.extend(left_out(all));
    said
}

/// What in the answers was not understood, the first few; none where all was.
pub(super) fn left_out(all: &Loadout) -> Option<String> {
    let mut list = (all.odd.iter().take(6).cloned())
        .collect::<Vec<_>>()
        .join("; ");
    if all.odd.len() > 6 {
        list.push_str("; …");
    }
    let said = tr("Not understood in multiACE's answer, and left out: %s");
    (!list.is_empty()).then(|| said.replace("%s", &list))
}

/// How many filaments there are after it (`plan_apply`): as many as the
/// highest tool taken needs. None is taken from a project with objects.
fn count_after(highest: usize, count: usize, bare: bool) -> usize {
    match bare {
        true => highest + 1,
        false => count.max(highest + 1),
    }
}

/// `filament_edit`'s `sync` with `multiace`: the tools ticked, each `{ tool,
/// preset, colour }`, either of these null where the filament keeps its own.
pub(super) fn asked(
    args: &Value,
    count: usize,
    file: Option<&super::File>,
) -> Result<Asked, String> {
    let mut taken: Vec<(usize, Option<String>, Option<String>)> = Vec::new();
    for one in args["multiace"].as_array().into_iter().flatten() {
        let tool = one["tool"].as_u64().and_then(|at| usize::try_from(at).ok());
        let tool = tool
            .filter(|at| *at < loadout::TOOLS)
            .ok_or("multiace: a tool from 0 to 19 is needed")?;
        if taken.iter().any(|(had, ..)| *had == tool) {
            return Err(format!("multiace: tool {tool} twice"));
        }
        let colour = one["colour"].as_str().map(str::to_owned);
        if let Some(odd) = colour.as_ref().filter(|colour| rgb(colour).is_none()) {
            return Err(format!("{odd}: not a colour"));
        }
        let preset = one["preset"].as_str().map(str::to_owned);
        taken.push((tool, preset, colour));
    }
    let highest =
        (taken.iter().map(|(tool, ..)| *tool).max()).ok_or("multiace: no tool is taken")?;
    let bare = file.is_none_or(|file| file.model.objects().is_empty());
    Ok(Asked::some(count_after(highest, count, bare), taken))
}

impl Session {
    /// `multiace_sync`: without an `address`, where multiACE may be
    /// (`typed`: the address used last): `{ addresses, count, bare, mixes }`.
    /// With one, what is loaded there: `{ version, notes, tools [{ tool,
    /// where, name, colour, preset, standing, loaded, ticked }] }`. Or
    /// `{ problem }`.
    pub(super) fn multiace_sync(&self, args: &Value) -> Result<Value, String> {
        let stage = self.stage_of(args)?;
        let choices = {
            let state = lock(&self.state);
            state.projects[state.target(args)?].choices.clone()
        };
        if !choices.from_presets {
            return Ok(json!({ "problem": tr(OWN_SETTINGS) }));
        }
        let (printer, chosen) = self.target(args)?;
        if !has_virtual_tools(&printer.settings) {
            return Err("The project's printer has no tools that multiACE feeds.".into());
        }
        let Some(address) = args["address"].as_str() else {
            let known = self.known_addresses(&printer, &chosen.connection.print_host);
            let file = stage.file.as_deref();
            return Ok(json!({
                "addresses": addresses(args["typed"].as_str().unwrap_or_default(), known),
                "count": file.map_or_else(
                    || Model::new().filament_count(),
                    |file| file.model.filament_count(),
                ),
                "bare": file.is_none_or(|file| file.model.objects().is_empty()),
                "mixes": file.is_some_and(|file| !file.model.mixed().is_empty()),
            }));
        };
        let cafile = &chosen.connection.printhost_cafile;
        let all = match loadout::read(address, cafile, self.hosts.timeouts) {
            Ok(all) => all,
            Err(why) => return Ok(json!({ "problem": why })),
        };
        let candidates = self.candidates(&choices)?;
        let tools: Vec<Value> = (all.tools.iter().enumerate())
            .map(|(at, tool)| {
                let loaded = tool.source.is_some();
                let material = match tool.material.as_str() {
                    "" => "?",
                    material => material,
                };
                let name = [tool.brand.as_str(), material, tool.subtype.as_str()]
                    .into_iter()
                    .filter(|part| !part.is_empty())
                    .collect::<Vec<_>>()
                    .join(" ");
                let preset = preset_for(&candidates, tool);
                // A spool of which nothing is known has nothing to give.
                let gives = preset.is_some() || !tool.colour.is_empty();
                json!({
                    "tool": at,
                    "where": place(at, all.base),
                    "name": if loaded { name } else { String::new() },
                    "colour": (!tool.colour.is_empty()).then(|| tool.colour.to_uppercase()),
                    "preset": preset,
                    "standing": standing(at, tool),
                    "loaded": loaded && gives,
                    "ticked": tool.reliable() && gives,
                })
            })
            .collect();
        Ok(json!({ "version": all.version, "notes": notes(&all), "tools": tools }))
    }
}

#[cfg(test)]
#[path = "multiace_sync_tests.rs"]
mod tests;
