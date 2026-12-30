//! multiACE's preflight, asked by the app in place of its web page: a plate
//! is sent, the answer says which spool each filament would get, and the
//! print is started with the assignment the person confirmed. From the
//! add-on's own source (github.com/decay71/multiACE, web/backend/main.py and
//! preflight_core.py) and its docs/LOADOUT_API.md:
//!
//! - `POST /multiace/api/preflight`, multipart, `file`: the report, with a
//!   `token` that stands for the file on the printer. Starts nothing.
//! - `POST /multiace/api/preflight/print`: `token`, `mode`, `head_plan`,
//!   `head_assignment`, `head_copies`. The printer writes the swaps into the
//!   file and **starts** it; the answer is a `job_id`.
//! - `GET /multiace/api/preflight/print/status?job_id=`: how far that is.
//!
//! All of them are older, but only from 1.94 on does every report name its
//! `targets`, and before 1.90.2 a start in multi mode was laid out on head
//! mode's wiring: [`knows`] refuses what is older.
//!
//! `head_copies` left out or empty lets the printer add further spools of the
//! same colour by itself, which nobody has seen. It is sent with each
//! filament's own target, which the printer takes for no copy at all: the
//! print uses the slots confirmed, and no others.

use std::collections::BTreeMap;

use serde_json::{Value, json};

use super::loadout::{HEADS, Loadout, number, slot_of, text, tool_of};
use super::{Failure, Form, Http, Progress, detail};
use crate::api::i18n::tr;

const PREFLIGHT: &str = "multiace/api/preflight";
const PRINT: &str = "multiace/api/preflight/print";
const STATUS: &str = "multiace/api/preflight/print/status";

/// The first version whose preflight is asked from here.
const SINCE: (u32, u32) = (1, 94);

/// Whether a version ("1.97b", "v2.01.1") is [`SINCE`] or newer; one that is
/// not said is not.
pub fn knows(version: &str) -> bool {
    let mut parts = version.trim().trim_start_matches(['v', 'V']).split('.');
    let mut next = || -> Option<u32> {
        let part = parts.next()?;
        let end = part
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(part.len());
        part[..end].parse().ok()
    };
    matches!((next(), next()), (Some(major), Some(minor)) if (major, minor) >= SINCE)
}

/// What a filament can be printed from: a changer's slot, or a head's own
/// spool.
#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    /// The printer's name for it: `slot-0-3`, `feeder-2`.
    pub id: String,
    pub head: usize,
    /// Its place among [`Loadout::tools`].
    pub tool: usize,
    pub material: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    pub token: String,
    /// The filaments the printer found in the file, by tool, and the target
    /// it proposes for each.
    pub proposed: BTreeMap<usize, Option<String>>,
    pub targets: Vec<Target>,
    /// It would print from more than one spool of a colour.
    pub copies: bool,
}

/// A target, where its name is that of its head or slot; anything else would
/// be a spool other than the one shown.
fn target_of(entry: &Value) -> Option<Target> {
    let id = entry["id"].as_str()?;
    let head = usize::try_from(number(entry, &["head"])?).ok()?;
    let (tool, name) = match entry["kind"].as_str()? {
        "pin" => (head, format!("feeder-{head}")),
        "ace" => {
            let tool = tool_of(number(entry, &["ace"]), number(entry, &["slot"]))?;
            let (unit, slot) = slot_of(tool)?;
            (tool, format!("slot-{unit}-{slot}"))
        }
        _ => return None,
    };
    (head < HEADS && id == name).then(|| Target {
        id: name,
        head,
        tool,
        material: text(entry, &["material"]).to_uppercase(),
    })
}

/// The report as this app understands it; none where something in it that a
/// start hangs on is not as the add-on's source has it.
pub fn report_of(json: &Value) -> Option<Report> {
    let token = json["token"].as_str()?;
    let hex = |byte: u8| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte);
    if token.len() != 32 || !token.bytes().all(hex) || json["head_mode"] != true {
        return None;
    }
    let targets = (json["targets"].as_array()?.iter())
        .map(target_of)
        .collect::<Option<Vec<_>>>()?;
    let tool = |entry: &Value| usize::try_from(number(entry, &["t"])?).ok();
    let mut proposed = BTreeMap::new();
    for filament in json["slicer_colors"].as_array()? {
        proposed.insert(tool(filament)?, None);
    }
    for one in json["plans"]["loadout"]["mapping"].as_array()? {
        let id = match &one["target_id"] {
            Value::Null => None,
            id => Some(id.as_str()?.to_owned()),
        };
        if id
            .as_ref()
            .is_some_and(|id| !targets.iter().any(|target| target.id == *id))
        {
            return None;
        }
        *proposed.get_mut(&tool(one)?)? = id;
    }
    Some(Report {
        token: token.to_owned(),
        proposed,
        targets,
        copies: (json["copies"].as_object()).is_some_and(|copies| !copies.is_empty()),
    })
}

/// Sends the plate for its report.
pub fn report(
    http: &Http,
    name: &str,
    data: std::sync::Arc<Vec<u8>>,
    progress: &Progress,
) -> Result<Report, String> {
    let total = data.len();
    let form = Form::new().file("file", name, data, 0..total);
    // The printer reads the whole file before it answers, and is slow at it.
    let mut http = http.clone();
    http.timeouts.answer *= 5;
    let answer = match http.post_form(PREFLIGHT, &form, progress, (0, total as u64)) {
        Ok(answer) => answer,
        Err(Failure::Error(why)) => {
            return Err(format!(
                "{}\n\n{why}",
                tr("multiACE did not answer with its preflight. Nothing was started.")
            ));
        }
        Err(Failure::Cancelled) => return Err(tr("Cancelled")),
    };
    if !answer.ok() {
        let said = match answer.status {
            404 => tr("This multiACE has no preflight for other programs."),
            413 => tr("The file is too large for the preflight on the printer."),
            status => {
                tr("multiACE refused the preflight (HTTP %u).").replace("%u", &status.to_string())
            }
        };
        return Err(match detail(&answer) {
            detail if detail.is_empty() => said,
            detail => format!("{said}\n\n{} {detail}", tr("multiACE says:")),
        });
    }
    (answer.json().as_ref().and_then(report_of)).ok_or_else(|| {
        tr("multiACE's preflight is not one this app understands. Nothing was started.")
    })
}

/// What a start came to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Start {
    /// Taken: the printer works on it under this name.
    Job(String),
    /// Refused, so not started.
    Refused(String),
    /// Sent, and no answer that says whether it was taken.
    Unknown(String),
}

/// Starts the print, **once**: whatever comes back, nothing is sent again.
pub fn start(http: &Http, token: &str, assignment: &BTreeMap<usize, String>) -> Start {
    let own: BTreeMap<_, _> = assignment.iter().map(|(t, id)| (t, [id])).collect();
    let body = json!({
        "token": token,
        "mode": "head",
        "head_plan": "loadout",
        "head_assignment": assignment,
        "head_copies": own,
    });
    let answer = match http.post_json(PRINT, &body, http.timeouts.start) {
        Ok(answer) => answer,
        Err(why) => return Start::Unknown(why),
    };
    if (400..500).contains(&answer.status) {
        let why = match detail(&answer) {
            detail if detail.is_empty() => format!("HTTP {}", answer.status),
            detail => detail,
        };
        return Start::Refused(why);
    }
    let job = answer.json().filter(|_| answer.ok()).and_then(|json| {
        let job = json["job_id"].as_str()?;
        let plain = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'-';
        (!job.is_empty() && job.len() <= 64 && job.bytes().all(plain)).then(|| job.to_owned())
    });
    match job {
        Some(job) => Start::Job(job),
        None => Start::Unknown(format!("HTTP {}", answer.status)),
    }
}

/// How far a start is.
#[derive(Clone, Debug, PartialEq)]
pub enum Job {
    /// In percent, and the printer's word for what it does.
    Working(f64, String),
    /// The file was handed to the printer's own print service, to be printed.
    Done,
    Failed(String),
    /// The print service may have had the file already when it went wrong.
    Unsure(String),
    /// multiACE has no such job (any more).
    Gone,
    /// No answer this time.
    Silent(String),
}

/// Asks how far it is; only a question, so it may be asked again.
pub fn job(http: &Http, id: &str) -> Job {
    let answer = match http.get(&format!("{STATUS}?job_id={id}")) {
        Ok(answer) if answer.status == 404 => return Job::Gone,
        Ok(answer) if answer.ok() => answer,
        Ok(answer) => return Job::Silent(format!("HTTP {}", answer.status)),
        Err(why) => return Job::Silent(why),
    };
    let json = answer.json().unwrap_or_default();
    let (error, stage) = (text(&json, &["error"]), text(&json, &["stage"]));
    match (json["done"].as_bool(), error.is_empty()) {
        (Some(true), true) => Job::Done,
        (Some(true), false) if stage == "upload" || error.starts_with("moonraker") => {
            Job::Unsure(error)
        }
        (Some(true), false) => Job::Failed(error),
        (Some(false), _) => Job::Working(json["percent"].as_f64().unwrap_or_default(), stage),
        (None, _) => Job::Silent(tr("multiACE's answer was not understood.")),
    }
}

/// Why the printer cannot be given a print now, by its own state; none where
/// it is idle.
pub fn not_idle(all: &Loadout) -> Option<String> {
    if !all.state_read || all.printer.is_empty() {
        return Some(tr("multiACE does not say whether the printer is idle."));
    }
    if all.swapping {
        return Some(tr("The printer is moving filament."));
    }
    let idle = ["idle", "ready", "complete"].contains(&all.printer.as_str());
    (!idle).then(|| tr("The printer is not idle: %s").replace("%s", &all.printer))
}

/// The tools, heads and units that are not as they were; empty where all is.
pub struct Changed {
    pub tools: Vec<usize>,
    pub otherwise: bool,
}

pub fn changed(before: &Loadout, now: &Loadout) -> Changed {
    // The printer's word for a slot's state comes and goes by itself.
    let spool = |all: &Loadout, at: usize| {
        let mut tool = all.tools[at].clone();
        tool.status.clear();
        tool
    };
    let there = |all: &Loadout| -> Vec<_> { all.units.iter().map(|u| u.connected).collect() };
    let feeds = |all: &Loadout| -> Vec<_> { (0..HEADS).map(|head| all.feed(head)).collect() };
    Changed {
        tools: (0..before.tools.len())
            .filter(|at| spool(before, *at) != spool(now, *at))
            .collect(),
        otherwise: before.mode != now.mode
            || before.heads != now.heads
            || feeds(before) != feeds(now)
            || there(before) != there(now),
    }
}

#[cfg(test)]
mod tests;
