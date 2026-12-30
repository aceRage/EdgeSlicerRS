//! Device's multiACE card (GUI/MultiAceDevicePanel.cpp): the filament
//! changers on a Snapmaker U1, what their slots and the heads hold, how the
//! heads are fed, and whether a file waits for the preflight. It only reads:
//! nothing here changes anything on the printer.
//!
//! **Differs**: the temperature of a unit, which the reference reads and does
//! not show; whatever in the answers is not understood is told
//! ([`super::multiace_sync::left_out`]); a head whose load failed is not said
//! to hold the filament; and in head mode a head on an empty side feeder is
//! said to be on it, where the reference has it on a unit
//! ([`loadout::Loadout::feed`]).

use serde_json::{Value, json};

use super::Session;
use super::i18n::tr;
use super::multiace_sync::left_out;
use super::print_host::has_virtual_tools;
use crate::hosts::multiace::loadout::{self, Feed, HEADS, Loadout, Source, Tool};
use crate::hosts::multiace::{Inbox, PAGE};

/// `%1%`, `%2%`, .. of a message, and `%%`, a percent sign.
pub(super) fn filled(message: &str, values: &[&str]) -> String {
    let message = tr(message).replace("%%", "%");
    (1..).zip(values).fold(message, |text, (at, value)| {
        text.replace(&format!("%{at}%"), value)
    })
}

/// `mode_text`.
fn mode(mode: &str) -> String {
    match mode {
        "multi" => tr("multi mode (slot N of every unit feeds head N)"),
        "head" => tr("head mode (one unit per head)"),
        "normal" => tr("normal mode (multiACE does not feed the heads)"),
        "" => tr("mode not reported"),
        other => other.to_owned(),
    }
}

/// `source_text`.
fn known(source: Source) -> String {
    tr(match source {
        Source::Rfid => "RFID tag",
        Source::Override => "set on the printer",
        Source::Known => "known",
        Source::HandFed => "fed by hand",
        Source::Derived => "from an earlier print (not checked)",
    })
}

/// The line over the heads: which multiACE, and how it feeds them.
fn title(all: &Loadout) -> String {
    let which = match all.version.as_str() {
        "" => "multiACE".to_owned(),
        version => filled("multiACE %1%", &[version]),
    };
    format!("{which} · {}", mode(&all.mode))
}

fn head(all: &Loadout, at: usize) -> Value {
    let number = |at: usize| (at + all.base).to_string();
    let (row, own) = (&all.heads[at], &all.tools[at]);
    let feed = match all.feed(at) {
        Feed::AnyUnit => filled("slot %1% of any unit", &[&number(at)]),
        Feed::Unit(unit) => filled("unit %1%", &[&number(unit)]),
        Feed::SideFeeder => tr("side feeder"),
        Feed::HandFed => tr("fed by hand"),
        Feed::Stock => tr("stock feed"),
        Feed::Unknown => tr("feed not reported"),
    };
    let (mut material, mut colour, mut holds) = (own.material.clone(), &own.colour, String::new());
    if material.is_empty()
        && colour.is_empty()
        && let Some((unit, slot)) = row.loaded
    {
        let from = &all.slots(unit)[slot];
        let place = [number(unit), number(slot)];
        let place = [place[0].as_str(), place[1].as_str()];
        if row.failed {
            holds = filled("loading unit %1% slot %2% failed", &place);
        } else {
            material.clone_from(&from.material);
            colour = &from.colour;
            holds = filled("holds unit %1% slot %2%", &place);
        }
    }
    json!({
        "name": filled("Head %1%", &[&number(at)]),
        "nozzle": row.nozzle,
        "feed": feed,
        "material": material,
        "colour": colour,
        "holds": holds,
        "failed": row.failed && !holds.is_empty(),
    })
}

fn slot(all: &Loadout, unit: usize, at: usize, tool: &Tool) -> Value {
    let number = |at: usize| (at + all.base).to_string();
    let made = [tool.brand.as_str(), tool.subtype.as_str()]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let state = match tool.source {
        Some(_) if tool.material.is_empty() => tr("unknown material"),
        Some(_) => String::new(),
        None if tool.empty => tr("empty"),
        None => tr("nothing reported"),
    };
    let place = filled(
        "Unit %1% slot %2% = tool T%3% in the multiACE profile",
        &[
            &number(unit),
            &number(at),
            &(HEADS + unit * 4 + at).to_string(),
        ],
    );
    let status = match tool.empty {
        true => String::new(),
        false => tool.status.clone(),
    };
    let detail: Vec<String> = [
        state,
        made,
        tool.source.map(known).unwrap_or_default(),
        status,
        tool.colour.clone(),
    ]
    .into_iter()
    .filter(|part| !part.is_empty())
    .collect();
    json!({
        "name": number(at),
        "loaded": tool.source.is_some(),
        "hint": tool.hint(),
        "empty": tool.empty,
        "material": tool.material,
        "colour": tool.colour,
        "detail": format!("{}\n{place}", detail.join(" · ")),
    })
}

fn unit(all: &Loadout, at: usize) -> Value {
    let row = &all.units[at];
    let mut name = filled("Unit %1%", &[&(at + all.base).to_string()]);
    if !row.name.is_empty() {
        name = format!("{name} ({})", row.name);
    }
    let whole = |value: f64| format!("{value:.0}");
    let mut said = Vec::new();
    match row.connected {
        Some(true) => said.push(tr("connected")),
        Some(false) => said.push(tr("not connected")),
        None => {}
    }
    // What a unit that is off measured last is not what it is now.
    if row.connected != Some(false) {
        said.extend((row.humidity).map(|value| filled("humidity %1%%%", &[&whole(value)])));
        said.extend(row.temperature.map(|value| format!("{} °C", whole(value))));
        if !row.dryer.is_empty() {
            said.push(filled("dryer %1%", &[&row.dryer]));
        }
    }
    let slots: Vec<Value> = (all.slots(at).iter().enumerate())
        .map(|(slot_at, tool)| slot(all, at, slot_at, tool))
        .collect();
    json!({
        "name": name,
        "said": said.join(" · "),
        "off": row.connected == Some(false),
        "slots": slots,
    })
}

/// The first thing to see after a send (`rebuild`); empty where nothing is
/// known of the inbox.
fn waiting(inbox: &Inbox) -> String {
    match inbox {
        Inbox::Waiting(name) if name.is_empty() => tr(
            "A file is waiting for the preflight. Press Open preflight to check the swaps and start the print.",
        ),
        Inbox::Waiting(name) => filled(
            "Waiting for the preflight: %1%. Press Open preflight to check the swaps and start the print.",
            &[name],
        ),
        Inbox::Empty => tr("No file is waiting in the multiACE inbox."),
        Inbox::Missing => {
            tr("This multiACE has no slicer inbox: update multiACE to send files from EdgeSlicer.")
        }
        Inbox::Unknown => String::new(),
    }
}

impl Session {
    /// `multiace_device`: what the multiACE at `address` (the printer's own
    /// without one) shows: `{ page, inbox, waiting, title, notes, heads [{
    /// name, nozzle, feed, material, colour, holds, failed }], units [{ name,
    /// said, off, slots [{ name, loaded, hint, empty, material, colour, detail
    /// }] }] }`. `heads` and `units` are missing, with `{ problem,
    /// unreachable }`, where they could not be read.
    pub(super) fn multiace_device(&self, args: &Value) -> Result<Value, String> {
        let (printer, chosen) = self.target(args)?;
        if chosen.cloud.is_some() || !has_virtual_tools(&printer.settings) {
            return Err("This printer has no multiACE that can be reached.".into());
        }
        let own = chosen.connection.print_host.as_str();
        let address = args["address"].as_str().unwrap_or(own);
        let cafile = &chosen.connection.printhost_cafile;
        let look = match loadout::look(address, cafile, self.hosts.timeouts) {
            Ok(look) => look,
            Err(why) => return Ok(json!({ "problem": why, "unreachable": false })),
        };
        let mut told = json!({
            "page": format!("{}{PAGE}", look.origin),
            "inbox": waiting(&look.inbox),
            "waiting": matches!(look.inbox, Inbox::Waiting(_)),
        });
        let more = match look.loadout {
            Err(why) => json!({ "problem": why, "unreachable": look.unreachable }),
            Ok(all) => json!({
                "title": title(&all),
                "notes": left_out(&all),
                "heads": (0..HEADS).map(|at| head(&all, at)).collect::<Vec<_>>(),
                "units": all.cards().map(|at| unit(&all, at)).collect::<Vec<_>>(),
            }),
        };
        if let (Some(told), Value::Object(more)) = (told.as_object_mut(), more) {
            told.extend(more);
        }
        Ok(told)
    }
}

#[cfg(test)]
#[path = "multiace_device_tests.rs"]
mod tests;
