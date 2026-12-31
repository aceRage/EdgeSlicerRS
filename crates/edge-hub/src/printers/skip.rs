//! Leaving objects out of a running print, from the phone
//! (GUI/SkipObjects.cpp, `RemoteControl::prepare_skip_objects`).
//!
//! It cannot be undone, so nothing is taken from what the hub or the phone
//! remembers: the printer is taken for this one command first, then read
//! anew, then every rule is held to that reading, and then it is told. Two
//! phones at once can so not leave none between them.
//!
//! Beyond the C++: a phone names objects only, not the print it means. The
//! question "Skip 2 objects?" left open while another print begins would
//! skip in that one, where the names are the same (the same file again, say).
//! Here the hub knows which print it last listed to that phone, and refuses
//! for another. And afterwards the printer is asked whether it did it.

use std::{
    collections::HashMap,
    net::IpAddr,
    time::{Duration, Instant},
};

use edge_devices::{
    desk::Found,
    device::parts::{
        Cannot, Job as Print, LABELS_OFF, NOT_KLIPPER, Part, Parts, Skipping, same, unsupported,
    },
};
use serde_json::{Value, json};

use super::{Board, Inner, Known, Listed, ask, finish, lock, put};
use crate::http::Answer;

/// What the control route and the jobs call it.
pub(crate) const ACTION: &str = "skip_objects";

/// SkipObjects.cpp `MAX_IDS`, `MAX_ID_LEN`, `MAX_CSV_LEN`.
const MOST: usize = 500;
const LONGEST: usize = 255;
pub(crate) const FORM: usize = 64 * 1024;

const NOTHING: &str = "Nothing is printing.";
const OFFLINE: &str = "The printer is offline.";
const NONE_PICKED: &str = "Pick at least one object to skip.";
const NOT_ONE: &str = "That isn't an object id this printer reported.";
const TOO_MANY: &str = "Too many objects in one request.";
const CONFIRM: &str = "Skipping objects can't be undone, so the request needs confirm=1.";
const ALL: &str = "That would skip every object left. Use Stop instead.";
const OTHER_PRINT: &str =
    "Another print is running than the one you picked from. Look at its objects first.";
const NOT_LISTED: &str = "Look at the objects once more, then pick again.";
const NOT_SEEN: &str = "The printer was told, but does not show it as skipped yet. Look at the list again before you skip more.";

/// How long the printer may take to show what it did.
const SHOWS: Duration = Duration::from_secs(6);

/// Which print each phone was last shown the objects of.
#[derive(Default)]
pub(super) struct Lists(HashMap<(String, IpAddr), Print>);

impl Lists {
    const KEPT: usize = 256;

    fn put(&mut self, printer: &str, phone: IpAddr, print: Print) {
        let key = (printer.to_owned(), phone);
        if self.0.len() >= Self::KEPT && !self.0.contains_key(&key) {
            let oldest = (self.0.iter()).min_by_key(|(_, print)| print.at);
            if let Some(oldest) = oldest.map(|(key, _)| key.clone()) {
                self.0.remove(&oldest);
            }
        }
        self.0.insert(key, print);
    }

    /// Those of printers that are gone go too.
    pub(super) fn keep(&mut self, there: impl Fn(&str) -> bool) {
        self.0.retain(|(printer, _), _| there(printer));
    }
}

fn no_printer() -> Cannot {
    Cannot::new(404, "no_printer", "no such printer")
}

/// The answer of both routes: what they give, or why not, as the apps read
/// it (`error_json`).
pub(crate) fn answer(said: Result<Value, Cannot>) -> Answer {
    match said {
        Ok(said) => Answer::json(200, &said),
        Err(why) => Answer::json(
            why.status,
            &json!({ "error": why.code, "code": why.status, "message": why.message }),
        ),
    }
}

/// `skip_objects` of a printer's row.
pub(super) fn row(known: &Known) -> Value {
    let cannot = |reason: &str, message: &str| json!({ "available": false, "reason": reason, "message": message });
    let Some(reading) = known.reading.as_ref().filter(|_| known.online) else {
        return cannot("offline", OFFLINE);
    };
    if !matches!(reading.state.as_str(), "printing" | "paused") {
        return cannot("not_printing", NOTHING);
    }
    match &reading.skipping {
        Skipping::Not => cannot("unsupported", NOT_KLIPPER),
        Skipping::Cannot(why) => cannot(why.code, &why.message),
        Skipping::Can { total, skipped } => {
            json!({ "available": true, "total": total, "skipped": skipped })
        }
    }
}

/// "<name>_ID_<n>_COPY_<m>", as the slicer labels an object: its name, the
/// object's number and the copy's (`parse_label`).
fn label(id: &str) -> Option<(&str, u64, u64)> {
    fn number<'a>(text: &'a str, before: &str) -> Option<(&'a str, u64)> {
        let digits = text.bytes().rev().take_while(u8::is_ascii_digit).count();
        let (rest, digits) = text.split_at(text.len() - digits);
        let at = rest.len().checked_sub(before.len())?;
        (rest.is_char_boundary(at) && rest[at..].eq_ignore_ascii_case(before))
            .then_some((&rest[..at], digits.parse().ok()?))
    }
    let (rest, copy) = number(id, "_COPY_")?;
    let (name, object) = number(rest, "_ID_")?;
    (!name.is_empty()).then_some((name, object, copy))
}

/// "BENCHY_3DBENCHY" as "Benchy 3dbenchy" (`title_words`): Klipper has its
/// names in capitals.
fn words(name: &str) -> String {
    let words = name.split('_').filter(|word| !word.is_empty());
    let word = |word: &str| {
        let mut letters = word.chars();
        let first = letters.next().map(|c| c.to_ascii_uppercase());
        first
            .into_iter()
            .chain(letters.map(|c| c.to_ascii_lowercase()))
            .collect::<String>()
    };
    words.map(word).collect::<Vec<_>>().join(" ")
}

/// A name for each, the second and later copies of one object numbered
/// (`display_names`).
fn names(all: &[Part]) -> Vec<String> {
    let mut groups: HashMap<(String, u64), Vec<(u64, usize)>> = HashMap::new();
    let mut names = Vec::with_capacity(all.len());
    for (at, part) in all.iter().enumerate() {
        let (name, group) = match (&part.name, label(&part.id)) {
            (Some(name), _) => (name.clone(), Some(((name.clone(), 0), at as u64))),
            (None, Some((name, object, copy))) => (
                words(name),
                Some(((name.to_ascii_uppercase(), object), copy)),
            ),
            (None, None) => (String::new(), None),
        };
        match group.filter(|_| !name.is_empty()) {
            Some((group, copy)) => groups.entry(group).or_default().push((copy, at)),
            None => {
                names.push(part.id.clone());
                continue;
            }
        }
        names.push(name);
    }
    for copies in groups.values_mut() {
        copies.sort_unstable();
        for (number, (_, at)) in copies.iter().enumerate().skip(1) {
            names[*at] = format!("{} ({})", names[*at], number + 1);
        }
    }
    names
}

/// `objects_json`.
fn listing(listed: &Listed, parts: &Parts) -> Value {
    let names = names(&parts.all);
    let objects: Vec<Value> = (parts.all.iter().zip(names))
        .map(|(part, name)| {
            json!({
                "id": part.id, "name": listed.told(&name, LONGEST), "center": part.center,
                "polygon": part.outline, "skipped": part.skipped, "current": part.current,
            })
        })
        .collect();
    let mut out = json!({
        "printer": { "id": listed.id, "name": listed.name, "kind": listed.kind },
        "source": parts.source,
        "printing": parts.printing,
        "bed": parts.bed.map(|[low, high]| json!({ "min": low, "max": high })),
        "can_skip": parts.printing,
        "objects": objects,
    });
    if !parts.printing {
        out["reason"] = json!("not_printing");
        out["message"] = json!(NOTHING);
    }
    out
}

/// The ids of a phone's form, each once (`check_form`).
fn picked(ids: &str, confirmed: bool) -> Result<Vec<String>, Cannot> {
    let bad = |why: &str| Err(Cannot::new(400, "bad_ids", why));
    if ids.len() > FORM {
        return bad(TOO_MANY);
    }
    if ids.trim().is_empty() {
        return bad(NONE_PICKED);
    }
    let mut out: Vec<String> = Vec::new();
    for id in ids.split(',').map(|id| id.trim_matches([' ', '\t'])) {
        let odd = |b: u8| b <= 0x20 || matches!(b, 0x7f | b';' | b'#');
        if id.is_empty() || id.len() > LONGEST || id.bytes().any(odd) {
            return bad(NOT_ONE);
        }
        if !out.iter().any(|seen| same(seen, id)) {
            if out.len() == MOST {
                return bad(TOO_MANY);
            }
            out.push(id.to_owned());
        }
    }
    if !confirmed {
        return Err(Cannot::new(400, "confirm", CONFIRM));
    }
    Ok(out)
}

/// The rules, against a reading just made (`check_against`): the ids as the
/// printer spells them. `seen` is the print the phone was shown.
fn checked(ids: &[String], parts: &Parts, seen: Option<&Print>) -> Result<Vec<String>, Cannot> {
    let refuse = |code, why: &str| Err(Cannot::new(409, code, why));
    if !parts.printing {
        return refuse("not_printing", NOTHING);
    }
    if parts.all.is_empty() {
        return refuse("labels_off", LABELS_OFF);
    }
    match seen {
        None => return refuse("stale_list", NOT_LISTED),
        Some(seen) if !seen.is(&parts.job) => return refuse("stale_list", OTHER_PRINT),
        Some(_) => {}
    }
    let mut out = Vec::with_capacity(ids.len());
    for id in ids {
        let mut found = parts.all.iter().filter(|part| same(&part.id, id));
        let Some(part) = found.next() else {
            return refuse(
                "unknown_object",
                &format!("Object {id} isn't in this print."),
            );
        };
        if part.skipped {
            let why = format!("Object {} is already skipped.", part.id);
            return refuse("already_skipped", &why);
        }
        out.push(part.id.clone());
    }
    let stays = |part: &Part| !part.skipped && !out.iter().any(|id| same(id, &part.id));
    if !parts.all.iter().any(stays) {
        return Err(Cannot::new(400, "would_skip_all", ALL));
    }
    Ok(out)
}

/// A printer taken for one command. Let go of without a word, it is said
/// that nothing is known.
struct Taken {
    inner: std::sync::Arc<Inner>,
    number: u64,
    told: bool,
}

impl Taken {
    fn finish(mut self, sent: Result<(), String>) {
        self.told = true;
        finish(&self.inner, self.number, sent);
    }

    /// As if it had never been asked for.
    fn forget(mut self) {
        self.told = true;
        lock(&self.inner.state)
            .jobs
            .retain(|job| job.id != self.number);
    }
}

impl Drop for Taken {
    fn drop(&mut self) {
        if !self.told {
            finish(&self.inner, self.number, Err(NOT_SEEN.into()));
        }
    }
}

impl Board {
    fn listed(&self, id: &str) -> Result<Listed, Cannot> {
        (lock(&self.0.state).known.iter())
            .find(|known| known.listed.id == id)
            .map(|known| known.listed.clone())
            .ok_or_else(no_printer)
    }

    /// The printer, and its objects as they are now.
    fn parts(&self, listed: &Listed) -> Result<(Found, Parts), Cannot> {
        let said = |why: Cannot| Cannot {
            message: listed.said(&why.message),
            ..why
        };
        let found = match self.0.source.found(&self.0.desk, &listed.id) {
            Ok(Some(found)) => found,
            Ok(None) => return Err(unsupported(NOT_KLIPPER)),
            Err(error) => return Err(said(Cannot::new(409, "offline", error))),
        };
        let parts = found.device.parts().map_err(said)?;
        Ok((found, parts))
    }

    /// `GET …/api/printers/<id>/objects`, for the phone at `phone`.
    pub fn objects(&self, id: &str, phone: IpAddr) -> Result<Value, Cannot> {
        let listed = self.listed(id)?;
        let (_, parts) = self.parts(&listed)?;
        if parts.printing && parts.all.is_empty() {
            return Err(Cannot::new(409, "labels_off", LABELS_OFF));
        }
        let out = listing(&listed, &parts);
        lock(&self.0.state).lists.put(id, phone, parts.job);
        Ok(out)
    }

    /// `action=skip_objects`: the command's number, once every rule let it
    /// through and it is on its way.
    pub fn skip(
        &self,
        id: &str,
        phone: IpAddr,
        asked: &[(String, String)],
    ) -> Result<Value, Cannot> {
        let field = |key: &str| {
            (asked.iter().find(|(name, _)| name == key)).map_or("", |(_, value)| value.as_str())
        };
        let ids = picked(field("ids"), field("confirm") == "1")?;
        let listed = self.listed(id)?;
        let taken = self.take(id)?;
        let checks = || {
            let (found, parts) = self.parts(&listed)?;
            let seen = (lock(&self.0.state).lists.0.get(&(id.to_owned(), phone))).cloned();
            let ids = checked(&ids, &parts, seen.as_ref())?;
            Ok((found, parts.job, ids))
        };
        let (found, print, ids) = match checks() {
            Ok(ready) => ready,
            Err(why) => {
                taken.forget();
                return Err(why);
            }
        };
        if field("dry_run") == "1" {
            taken.forget();
            return Ok(json!({ "printer": id, "action": ACTION, "dry_run": true, "ids": ids }));
        }
        let (number, printer) = (taken.number, id.to_owned());
        std::thread::Builder::new()
            .name("hub command".into())
            .stack_size(512 * 1024)
            .spawn(move || {
                let inner = taken.inner.clone();
                let sent = found.device.skip(&ids);
                taken.finish(shown(&found, &print, &ids, sent));
                ask(&inner, &printer);
            })
            // Not begun, so not told: the one taken ended with the closure.
            .map_err(|error| Cannot::new(500, "busy", error.to_string()))?;
        Ok(json!({ "job": number, "printer": id, "action": ACTION, "mode": ACTION }))
    }

    fn take(&self, id: &str) -> Result<Taken, Cannot> {
        let mut state = lock(&self.0.state);
        if (state.jobs.iter()).any(|job| job.printer == id && job.state == "running") {
            return Err(Cannot::new(
                409,
                "busy",
                "the printer is still busy with the last command",
            ));
        }
        let number = put(&mut state, id, ACTION);
        Ok(Taken {
            inner: self.0.clone(),
            number,
            told: false,
        })
    }
}

/// Whether the printer did what it was told, by its own word: a Klipper
/// takes a name it does not know as well, and a command whose answer was
/// lost may have been done.
fn shown(
    found: &Found,
    print: &Print,
    ids: &[String],
    sent: Result<(), String>,
) -> Result<(), String> {
    let until = Instant::now() + SHOWS;
    loop {
        // An answer that does not come says nothing against the printer's
        // own "done".
        let Ok(parts) = found.device.parts() else {
            return sent;
        };
        if !parts.printing || !print.is(&parts.job) {
            return sent;
        }
        let is_gone =
            |id: &String| (parts.all.iter()).any(|part| part.skipped && same(&part.id, id));
        if ids.iter().all(is_gone) {
            return Ok(());
        }
        if sent.is_err() || Instant::now() >= until {
            return sent.and(Err(NOT_SEEN.into()));
        }
        std::thread::sleep(Duration::from_millis(400));
    }
}

#[cfg(test)]
#[path = "skip_tests.rs"]
mod tests;
