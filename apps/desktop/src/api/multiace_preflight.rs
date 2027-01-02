//! A multiACE print, checked and started from the app: which spool each
//! filament of a plate gets, changeable, then the start on the person's word,
//! then what became of it. The reference has no such thing: it leaves the
//! plate in multiACE's inbox for the person to go on in the printer's web page
//! (GUI/MultiAceSendDialog.cpp), and that way stays beside this one.
//!
//! What keeps a print from starting wrong:
//! - `multiace_start` first answers with a question that names the printer, the
//!   file and each filament's spool; only the same assignment, confirmed,
//!   starts anything.
//! - The spools and the printer's state are read again right before, and what
//!   is not as it was shown, not idle or does not fit stops it.
//! - The review is used up before the one request that starts the print, so
//!   there is no second one. Without an answer to it the outcome is "not
//!   known", never a new try.

use std::collections::BTreeMap;
use std::sync::{Arc, Weak};

use edge_engine::PrintAction;
use serde_json::{Value, json};

use super::multiace_device::filled;
use super::multiace_sync::{left_out, place};
use super::print_history::{Sending, Way};
use super::print_host::{apply_sliced_nozzles, file_filaments, has_virtual_tools};
use super::sent::Carried;
use super::spoolman::Used;
use super::{Session, i18n, i18n::tr, lock, needed};
use crate::hosts::multiace::loadout::{self, Feed, HEADS, Loadout, slot_of};
use crate::hosts::multiace::preflight::{self, Job, Report, Start, Target};
use crate::hosts::multiace::{self, PAGE};
use crate::hosts::snapmaker::FileFilament;
use crate::hosts::{self, Http, Progress};

/// The calls answered here.
pub(super) const JSON: [&str; 3] = ["multiace_review", "multiace_start", "multiace_became"];

/// How often in a row the printer may not answer before it is given up on.
const SILENT: usize = 15;

/// Which target each filament prints from, by the file's tools.
type Assignment = BTreeMap<usize, String>;

/// A plate on the printer, waiting for the person's word.
struct Review {
    id: String,
    origin: String,
    http: Http,
    /// As the person knows it, with its address.
    printer: String,
    file: String,
    all: Loadout,
    report: Report,
    /// Those the print uses.
    filaments: Vec<FileFilament>,
    /// What the person was last asked about.
    asked: Option<Assignment>,
    sending: Sending,
    used: Used,
}

/// The last start, and what is known of it.
#[derive(Clone, Default)]
struct Run {
    id: String,
    /// "working", "started", "handed", "failed", "unknown".
    state: &'static str,
    percent: f64,
    said: String,
}

#[derive(Default)]
pub(super) struct Preflights {
    review: std::sync::Mutex<Option<Review>>,
    run: std::sync::Mutex<Run>,
}

fn mm(size: f64) -> String {
    let text = format!("{size:.2}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// Why a filament cannot print from a target; none where it can.
fn misfit(filament: &FileFilament, target: &Target, all: &Loadout) -> Option<String> {
    let tool = &all.tools[target.tool];
    let at = place(target.tool, all.base);
    let head = (target.head + all.base).to_string();
    if !tool.reliable() || tool.material.is_empty() {
        return Some(filled(
            "%1%: the printer does not say which filament is loaded.",
            &[&at],
        ));
    }
    let want = filament.filament_type.trim().to_uppercase();
    if want.is_empty() || want != tool.material || want != target.material {
        return Some(filled(
            "%1% holds %2%, not %3%.",
            &[&at, &tool.material, &want],
        ));
    }
    let feed = all.feed(target.head);
    let fed = match slot_of(target.tool) {
        Some((unit, _)) if all.units[unit].connected == Some(false) => {
            return Some(filled("%1%: the unit is not connected.", &[&at]));
        }
        Some((_, slot)) if feed == Feed::AnyUnit => slot == target.head,
        Some((unit, _)) => feed == Feed::Unit(unit),
        None => matches!(feed, Feed::HandFed | Feed::SideFeeder),
    };
    if !fed {
        return Some(filled("%1% does not feed head %2%.", &[&at, &head]));
    }
    let nozzle = all.heads[target.head].nozzle.unwrap_or_default();
    if nozzle <= 0.0 || filament.nozzle <= 0.0 {
        return Some(filled(
            "The nozzle size of head %1% is not known, so it cannot be checked against the plate.",
            &[&head],
        ));
    }
    ((nozzle - filament.nozzle).abs() > 0.001).then(|| {
        filled(
            "Head %1% has a %2% mm nozzle; the plate was sliced for %3% mm.",
            &[&head, &mm(nozzle), &mm(filament.nozzle)],
        )
    })
}

impl Review {
    fn target(&self, id: &str) -> Option<&Target> {
        self.report.targets.iter().find(|target| target.id == id)
    }

    /// "MMU 1, slot 2 (PETG #1188ff), head 2".
    fn target_said(&self, target: &Target) -> String {
        let tool = &self.all.tools[target.tool];
        let holds = [tool.material.as_str(), &tool.brand, &tool.colour]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        let head = (target.head + self.all.base).to_string();
        let at = place(target.tool, self.all.base);
        match target.tool < HEADS {
            true => format!("{at} ({holds})"),
            false => filled("%1% (%2%), head %3%", &[&at, &holds, &head]),
        }
    }

    /// The assignment `args` name, whole and fitting, or why it is not.
    fn assignment(&self, args: &Value, all: &Loadout) -> Result<Assignment, String> {
        let asked = args["assignment"]
            .as_object()
            .ok_or("assignment: needed, a target for each filament")?;
        if let Some(odd) = (asked.keys())
            .find(|key| !(self.filaments.iter()).any(|one| one.index.to_string() == **key))
        {
            return Err(format!("assignment: the plate does not print T{odd}"));
        }
        let mut assignment = Assignment::new();
        let mut problems = Vec::new();
        for filament in &self.filaments {
            let number = filament.number.to_string();
            let said = asked.get(&filament.index.to_string());
            let Some(id) = said.and_then(Value::as_str).filter(|id| !id.is_empty()) else {
                problems.push(filled("Filament %1% has no spool.", &[&number]));
                continue;
            };
            let target = (self.target(id)).ok_or_else(|| format!("{id}: not a target"))?;
            if let Some(why) = misfit(filament, target, all) {
                problems.push(format!("{} {why}", filled("Filament %1%:", &[&number])));
            }
            assignment.insert(filament.index, id.to_owned());
        }
        match problems.is_empty() {
            true => Ok(assignment),
            false => Err(problems.join("\n")),
        }
    }

    /// What is asked before the start: the printer, the file, each spool.
    fn question(&self, assignment: &Assignment) -> Value {
        let mut lines = vec![
            filled("Printer: %1%", &[&self.printer]),
            filled("File: %1%", &[&self.file]),
        ];
        for filament in &self.filaments {
            let target = (assignment.get(&filament.index)).and_then(|id| self.target(id));
            lines.push(filled(
                "Filament %1% (%2% %3%) from %4%",
                &[
                    &filament.number.to_string(),
                    &filament.filament_type,
                    &filament.color,
                    &target.map(|one| self.target_said(one)).unwrap_or_default(),
                ],
            ));
        }
        lines.push(tr("The print starts at once. Is the plate clear?"));
        json!({ "title": tr("Start the print?"), "lines": lines, "ok": tr("Start the print") })
    }

    fn json(&self) -> Value {
        let targets: Vec<Value> = (self.report.targets.iter())
            .map(|target| {
                json!({
                    "id": target.id,
                    "said": self.target_said(target),
                    "colour": self.all.tools[target.tool].colour,
                })
            })
            .collect();
        let filaments: Vec<Value> = (self.filaments.iter())
            .map(|filament| {
                let refused: serde_json::Map<String, Value> = (self.report.targets.iter())
                    .filter_map(|one| {
                        Some((one.id.clone(), misfit(filament, one, &self.all)?.into()))
                    })
                    .collect();
                let proposed = self.report.proposed.get(&filament.index).cloned().flatten();
                let why = match &proposed {
                    None => Some(tr("multiACE found no spool for it.")),
                    Some(id) => refused
                        .get(id)
                        .and_then(|why| Some(why.as_str()?.to_owned())),
                };
                let nothing = refused.len() == self.report.targets.len();
                json!({
                    "t": filament.index,
                    "number": filament.number,
                    "type": filament.filament_type,
                    "colour": filament.color,
                    "nozzle": filament.nozzle,
                    "target": proposed.filter(|id| !refused.contains_key(id)),
                    "why": why,
                    "missing": nothing.then(|| filled(
                        "No loaded spool fits filament %1%: load %2%, then check again.",
                        &[&filament.number.to_string(), &filament.filament_type],
                    )),
                    "refused": refused,
                })
            })
            .collect();
        let mut notes: Vec<String> = left_out(&self.all).into_iter().collect();
        notes.extend(preflight::not_idle(&self.all));
        if self.report.copies {
            notes.push(tr("multiACE would also print from further spools of the same colour. Started from here, it uses only the spools shown."));
        }
        json!({
            "review": self.id,
            "printer": self.printer,
            "file": self.file,
            "version": self.all.version,
            "targets": targets,
            "filaments": filaments,
            "notes": notes,
        })
    }
}

impl Session {
    pub(super) fn multiace_preflight_json(
        self: &Arc<Self>,
        name: &str,
        args: &Value,
    ) -> Result<Value, String> {
        match name {
            "multiace_review" => self.multiace_review(args),
            "multiace_start" => self.multiace_start(args),
            "multiace_became" => self.multiace_became(args),
            other => Err(format!("there is no call named {other}")),
        }
    }

    /// `multiace_review`: sends the plate to the multiACE at `address` to be
    /// checked, which starts nothing: `{ review, printer, file, version,
    /// targets [{ id, said, colour }], filaments [{ t, number, type, colour,
    /// nozzle, target, why, missing, refused { id: why } }], notes }`. Or
    /// `{ problem, inbox }`, `inbox` where "Send to multiACE" may still do.
    fn multiace_review(self: &Arc<Self>, args: &Value) -> Result<Value, String> {
        let name = multiace::inbox_name(needed(args, "name")?);
        let (done, plate) = self.done(args)?;
        let (text, _) = super::gcode_pictures::Drawn::of(args)?.put(&done, plate)?;
        let (printer, chosen) = self.target(args)?;
        if chosen.cloud.is_some() || !has_virtual_tools(&printer.settings) {
            return Err("This printer has no multiACE that can be reached.".into());
        }
        *lock(&self.hosts.preflights.review) = None;
        let problem = |why: String, inbox: bool| Ok(json!({ "problem": why, "inbox": inbox }));
        let cafile = &chosen.connection.printhost_cafile;
        let address = needed(args, "address")?;
        let (origin, http) = match loadout::reach(address, cafile, self.hosts.timeouts) {
            Ok(reached) => reached,
            Err(why) => return problem(why, false),
        };
        let all = match loadout::ask(&origin, &http) {
            Ok(all) => all,
            Err(refusal) => return problem(refusal.said, !refusal.unreachable),
        };
        if !preflight::knows(&all.version) {
            let which = match all.version.as_str() {
                "" => tr("of a version it does not say"),
                version => version.to_owned(),
            };
            return problem(
                filled(
                    "multiACE %1% cannot be started from here: that needs version 1.94 or newer. Update it on the printer, or use \"Send to multiACE\" and start the print in its own page.",
                    &[&which],
                ),
                true,
            );
        }
        if !["multi", "head"].contains(&all.mode.as_str()) {
            return problem(
                tr(
                    "multiACE does not feed the heads now: set it to multi or head mode on the printer.",
                ),
                false,
            );
        }
        let data = Arc::new(text.into_owned());
        let report = match preflight::report(&http, &name, data.clone(), &Progress::default()) {
            Ok(report) => report,
            Err(why) => return problem(why, true),
        };
        let mut filaments = file_filaments(&done.sliced);
        apply_sliced_nozzles(&mut filaments, &mut [], &done.sliced.settings);
        filaments.retain(|filament| filament.used);
        if !(report.proposed.keys()).eq(filaments.iter().map(|filament| &filament.index)) {
            return problem(
                tr(
                    "multiACE read other filaments from the file than this plate prints. Nothing was started.",
                ),
                true,
            );
        }
        let shown = hosts::Address::parse(&origin)?.shown().to_owned();
        let plates = [(plate, done.clone())];
        let way = Way {
            action: PrintAction::SentAndStarted,
            connection: "multiace",
            printer: "multiACE".into(),
            file: name.clone(),
        };
        let review = Review {
            id: hosts::uuid(),
            http,
            printer: format!("{} ({shown})", chosen.name),
            origin,
            file: name,
            all,
            report,
            filaments,
            asked: None,
            sending: (self.sending(args, &plates, &way)?)
                .carrying(self.sent_store(), || Some(Carried::Text(data))),
            used: self.spools_used(&plates),
        };
        let told = review.json();
        *lock(&self.hosts.preflights.review) = Some(review);
        Ok(told)
    }

    /// `multiace_start`: with a `review` and its `assignment` (`{ t: target
    /// }`) answers `{ confirm: { title, lines, ok } }`; with the same and
    /// `confirmed`, starts the print once and answers `{ run }`. Or
    /// `{ problem, again }`, with nothing started; `again`: the review no
    /// longer holds and the plate has to be checked anew.
    fn multiace_start(self: &Arc<Self>, args: &Value) -> Result<Value, String> {
        let id = needed(args, "review")?;
        let stop = |why: String, again: bool| Ok(json!({ "problem": why, "again": again }));
        // Out of the session while it is looked at: two clicks are one start.
        let mut held = lock(&self.hosts.preflights.review);
        let Some(mut review) = held.take_if(|review| review.id == id) else {
            return stop(tr("This check is used up. Check the plate again."), true);
        };
        let assignment = match review.assignment(args, &review.all) {
            Ok(assignment) => assignment,
            Err(why) => {
                *held = Some(review);
                return stop(why, false);
            }
        };
        if args["confirmed"] != true {
            let question = review.question(&assignment);
            review.asked = Some(assignment);
            *held = Some(review);
            return Ok(json!({ "confirm": question }));
        }
        if review.asked.take().as_ref() != Some(&assignment) {
            *held = Some(review);
            return Err("This is not the assignment that was asked about.".into());
        }
        drop(held);
        let back = |review: Review| *lock(&self.hosts.preflights.review) = Some(review);
        if lock(&self.hosts.preflights.run).state == "working" {
            back(review);
            return stop(another(), false);
        }

        // What was shown must still be so.
        let now = match loadout::ask(&review.origin, &review.http) {
            Ok(now) => now,
            Err(refusal) => {
                back(review);
                let said = tr(
                    "The printer could not be asked again before the start. Nothing was started.",
                );
                return stop(format!("{said}\n\n{}", refusal.said), false);
            }
        };
        let changed = preflight::changed(&review.all, &now);
        if !changed.tools.is_empty() || changed.otherwise {
            let mut said = tr(
                "The printer is no longer as it was checked. Nothing was started; check the plate again.",
            );
            for tool in changed.tools {
                said.push_str(&format!(
                    "\n{}",
                    filled("Changed: %1%", &[&place(tool, now.base)])
                ));
            }
            return stop(said, true);
        }
        if let Some(why) = preflight::not_idle(&now) {
            back(review);
            return stop(format!("{why} {}", tr("Nothing was started.")), false);
        }
        if let Err(why) = review.assignment(args, &now) {
            return stop(why, true);
        }

        let run = hosts::uuid();
        {
            let mut last = lock(&self.hosts.preflights.run);
            if last.state == "working" {
                return stop(another(), true);
            }
            *last = Run {
                id: run.clone(),
                state: "working",
                ..Run::default()
            };
        }
        // The review ends here, whatever comes of the one request.
        let session = Arc::downgrade(self);
        let language = lock(&self.language).clone();
        let following = run.clone();
        std::thread::spawn(move || {
            i18n::with(language, || {
                let start = preflight::start(&review.http, &review.report.token, &assignment);
                follow(&session, review, start, &following);
            });
        });
        Ok(json!({ "run": run }))
    }

    /// `multiace_became`: what is known of a start: `{ state ("working",
    /// "started", "handed", "failed", "unknown"), percent, said }`.
    fn multiace_became(&self, args: &Value) -> Result<Value, String> {
        let run = lock(&self.hosts.preflights.run).clone();
        if run.id.is_empty() || needed(args, "run")? != run.id {
            return Err("there is no such start".into());
        }
        Ok(json!({ "state": run.state, "percent": run.percent, "said": run.said }))
    }
}

fn another() -> String {
    tr("Another print is being started.")
}

fn unknown(origin: &str, why: &str) -> (&'static str, String) {
    let said = filled(
        "It is not known whether the print started. Look at the printer or at %1% before you send it again; nothing is sent a second time from here.",
        &[&format!("{origin}{PAGE}")],
    );
    ("unknown", format!("{said}\n\n{why}").trim_end().to_owned())
}

/// Watches a start to its end. It only asks; it never starts.
fn follow(session: &Weak<Session>, review: Review, start: Start, run: &str) {
    let http = &review.http;
    let tell = |state: &'static str, percent: f64, said: String| {
        let Some(session) = session.upgrade() else {
            return false;
        };
        let mut now = lock(&session.hosts.preflights.run);
        if now.id == run {
            (now.state, now.percent, now.said) = (state, percent, said);
        }
        true
    };
    let failed = |why: &str| {
        let said = tr("multiACE did not start the print:");
        ("failed", format!("{said} {why}"))
    };
    let (state, said) = match start {
        Start::Refused(why) => failed(&why),
        Start::Unknown(why) => unknown(&review.origin, &why),
        Start::Job(job) => {
            let mut silent = 0;
            loop {
                match preflight::job(http, &job) {
                    Job::Working(percent, stage) => {
                        silent = 0;
                        if !tell("working", percent, stage) {
                            return;
                        }
                    }
                    Job::Done => break handed(&review),
                    Job::Failed(why) => break failed(&why),
                    Job::Unsure(why) => break unknown(&review.origin, &why),
                    Job::Gone => {
                        let why = tr("multiACE no longer knows of this start.");
                        break unknown(&review.origin, &why);
                    }
                    Job::Silent(why) => {
                        silent += 1;
                        if silent == SILENT {
                            break unknown(&review.origin, &why);
                        }
                    }
                }
                std::thread::sleep(http.timeouts.ask / 8);
            }
        }
    };
    if let Some(session) = session.upgrade() {
        match state {
            "started" | "handed" => {
                session.sent(review.sending, None);
                session.take_off_spools(review.used);
            }
            // The plate went to the printer; more is not known.
            "unknown" => session.sent(review.sending, Some(PrintAction::UploadedOnly)),
            _ => {}
        }
    }
    tell(state, 100.0, said);
}

/// multiACE gave the file to the printer to be printed: what the printer
/// says of it.
fn handed(review: &Review) -> (&'static str, String) {
    let ask = || loadout::ask(&review.origin, &review.http).map(|now| now.printer);
    // It takes a moment to begin.
    let mut printer = ask();
    for _ in 0..5 {
        if printer.as_deref().is_ok_and(|state| state == "printing") {
            break;
        }
        std::thread::sleep(review.http.timeouts.ask / 8);
        printer = ask();
    }
    match printer.as_deref() {
        Ok("printing") => ("started", tr("The printer is printing.")),
        Ok(state) if !state.is_empty() => (
            "handed",
            filled(
                "multiACE handed the file to the printer to be printed. The printer says: %1%",
                &[state],
            ),
        ),
        _ => (
            "handed",
            tr(
                "multiACE handed the file to the printer to be printed. The printer's state could not be read.",
            ),
        ),
    }
}

#[cfg(test)]
#[path = "multiace_preflight_tests.rs"]
mod tests;
