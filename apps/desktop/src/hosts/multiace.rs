//! "Send to multiACE" (Utils/MultiAceSend.cpp, GUI/MultiAceSendDialog.cpp):
//! a plate sliced for a U1 with multiACE goes, as sliced, to the slicer
//! inbox of the filament changer on the printer, which matches the tools
//! (T4 and up, too, which no toolhead has) to its loaded spools. Nothing
//! prints until the person starts it in multiACE's own page.
//!
//! - `GET /multiace/api/preflight/inbox`: is there an inbox (404: none), and
//!   does a file wait in it (`pending`, `name`).
//! - `POST /multiace/api/preflight/inbox`, multipart, `file`.
//!
//! No key is sent: the inbox wants none.

pub mod loadout;
pub mod preflight;

use std::sync::Mutex;
use std::sync::atomic::Ordering;

use serde_json::Value;

use super::{Answer, Connection, Failure, Form, Host, Http, Progress, Timeouts, Upload};
use crate::api::i18n::tr;

const INBOX: &str = "multiace/api/preflight/inbox";
pub const PAGE: &str = "/multiace/";

/// The web origin multiACE is served on, from what the person typed
/// (`origin_of`); none where there is no usable host. Moonraker's port 7125 is
/// dropped, as `typed_address` drops it: multiACE is never served there.
pub fn origin_of(typed: &str) -> Option<String> {
    let typed = typed.trim();
    let (scheme, rest) = match typed.split_once("://") {
        Some((scheme, rest)) => (scheme.to_lowercase(), rest),
        None => ("http".to_owned(), typed),
    };
    if scheme != "http" && scheme != "https" {
        return None;
    }
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..end];
    let authority = authority.rsplit('@').next().unwrap_or_default();
    if authority.is_empty()
        || authority.starts_with(':')
        || authority.contains([' ', '\t', '\\', '"', '<', '>'])
    {
        return None;
    }
    // A bare IPv6 address gets its brackets.
    let mut authority = authority.to_owned();
    if !authority.starts_with('[') && authority.matches(':').count() > 1 {
        authority = format!("[{authority}]");
    }
    if scheme == "http"
        && let Some(host) = authority.strip_suffix(":7125")
    {
        authority = host.to_owned();
    }
    Some(format!("{scheme}://{authority}"))
}

/// The origin a file is sent to, or why there is none (the dialog's
/// `validate`).
pub fn origin(typed: &str) -> Result<String, String> {
    if typed.trim().is_empty() {
        return Err(tr("Enter the printer's IP address or host name."));
    }
    let origin = origin_of(typed).ok_or_else(|| {
        tr(
            "This is not an address EdgeSlicer can send to. Enter the printer's IP address or host name, for example 192.168.1.50.",
        )
    })?;
    // The reference tries it, and says that nobody answered.
    if loadout::is_cloud(&origin) {
        return Err(loadout::cloud_said());
    }
    Ok(origin)
}

/// The name a file is sent under (`inbox_file_name`): no folder, none of the
/// characters a host refuses, and an extension multiACE takes.
pub fn inbox_name(name: &str) -> String {
    let name = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let clean: String = (name.chars())
        .filter(|c| !"#*;:\"<>|?".contains(*c) && !c.is_control())
        .collect();
    let ends = |name: &str, end: &str| {
        name.len()
            .checked_sub(end.len())
            .filter(|at| name.is_char_boundary(*at) && name[*at..].eq_ignore_ascii_case(end))
    };
    let mut stem = clean.trim();
    if let Some(at) = [".gcode.3mf", ".3mf", ".bgcode"]
        .iter()
        .find_map(|end| ends(stem, end))
    {
        stem = &stem[..at];
    }
    let mut extension = ".gcode";
    if let Some(at) = [".gcode", ".gco", ".g"]
        .iter()
        .find_map(|end| ends(stem, end))
    {
        (stem, extension) = stem.split_at(at);
    }
    let stem = stem.trim();
    if stem.trim_matches([' ', '.']).is_empty() {
        return format!("plate_1{extension}");
    }
    format!("{stem}{extension}")
}

/// The server's own explanation (`detail_of`), empty for a web page.
fn detail(answer: &Answer) -> String {
    let line = |text: &str| -> String {
        let words: Vec<&str> = text.split_whitespace().collect();
        words.join(" ").chars().take(300).collect()
    };
    let body = answer.body.trim();
    if body.starts_with('<') {
        return String::new();
    }
    let Ok(json) = serde_json::from_str::<Value>(body) else {
        return line(body);
    };
    if let Some(text) = json.as_str() {
        return line(text);
    }
    ["detail", "error", "message"]
        .iter()
        .find_map(|key| {
            let said = &json[*key];
            let first = said.as_array().and_then(|list| {
                (list.iter()).find_map(|entry| entry.as_str().or(entry["msg"].as_str()))
            });
            said.as_str().or(first).or(said["message"].as_str())
        })
        .map(line)
        .unwrap_or_default()
}

/// What is in the inbox (`InboxStatus`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Inbox {
    /// Not asked, or not said.
    Unknown,
    Empty,
    /// A file, by its name; empty where it is not named.
    Waiting(String),
    /// A multiACE older than its inbox.
    Missing,
}

/// The name of the file waiting, by an answer; none where the answer does not
/// say whether there is one.
fn pending(answer: &Answer) -> Option<Option<String>> {
    let json = answer.json().filter(|_| answer.ok())?;
    let pending = &json["pending"];
    let pending = (pending.as_bool()).or_else(|| pending.as_f64().map(|n| n != 0.0))?;
    Some(pending.then(|| json["name"].as_str().unwrap_or_default().to_owned()))
}

/// Looks into the inbox (`inbox_status_of`), taking nothing out of it.
fn inbox(http: &Http) -> Inbox {
    match http.get(INBOX) {
        Ok(answer) if answer.status == 404 => Inbox::Missing,
        Ok(answer) => match pending(&answer) {
            Some(Some(name)) => Inbox::Waiting(name),
            Some(None) => Inbox::Empty,
            None => Inbox::Unknown,
        },
        Err(_) => Inbox::Unknown,
    }
}

/// One printer's inbox.
pub struct MultiAce {
    http: Http,
    origin: String,
    /// What to say of the file once it was taken.
    told: Mutex<String>,
}

impl MultiAce {
    pub fn new(typed: &str, cafile: &str, timeouts: Timeouts) -> Result<Self, String> {
        let origin = origin(typed)?;
        let connection = Connection {
            print_host: origin.clone(),
            printhost_cafile: cafile.to_owned(),
            ..Connection::default()
        };
        Ok(Self {
            http: Http::new(&connection, timeouts)?,
            origin,
            told: Mutex::default(),
        })
    }

    /// Why the inbox did not take the file, in the reference's words
    /// (`message_for`).
    fn refusal(&self, answer: &Answer) -> String {
        let said = match answer.status {
            404 => tr("There is no multiACE slicer inbox at %s. Either multiACE is not installed on this printer, or its version is too old to take files from a slicer. Install or update multiACE on the printer, or export the G-code and upload it in the multiACE web page.").replace("%s", &self.origin),
            400 => tr("multiACE refused the file: the file name, its extension or its content is not valid. It takes a G-code file (.gcode) that is not empty."),
            409 => tr("multiACE has already processed this file. Send the original export from EdgeSlicer again (slice and send the plate), not a file saved from multiACE."),
            413 => tr("The file is too large for the multiACE inbox. The size limit is a setting of multiACE on the printer."),
            status => tr("multiACE did not take the file (HTTP %u).").replace("%u", &status.to_string()),
        };
        match detail(answer) {
            detail if detail.is_empty() => said,
            detail => format!("{said}\n\n{} {detail}", tr("multiACE says:")),
        }
    }

    fn unreachable(&self, why: &str) -> String {
        Self::unreachable_at(&self.origin, why)
    }

    fn unreachable_at(origin: &str, why: &str) -> String {
        let said = tr(
            "Could not reach multiACE at %s. Check that the printer is on and on the same network as this computer.",
        );
        format!("{}\n\n{why}", said.replace("%s", origin))
    }

    /// The name of the file waiting in the inbox, if one is. Another answer
    /// than 404 lets the upload decide (`classify_probe`).
    fn waiting(&self) -> Result<Option<String>, String> {
        let answer = self.http.get(INBOX).map_err(|why| self.unreachable(&why))?;
        if answer.status == 404 {
            return Err(self.refusal(&answer));
        }
        let waiting = pending(&answer).flatten();
        Ok(waiting.filter(|name| !name.is_empty()))
    }
}

impl Host for MultiAce {
    fn test(&self) -> Result<(), String> {
        self.waiting().map(|_| ())
    }

    fn test_ok(&self) -> String {
        tr("multiACE answered: its slicer inbox is ready.")
    }

    fn test_failed(&self, reason: &str) -> String {
        format!(
            "{}\n\n{reason}",
            tr("Could not reach the multiACE slicer inbox.")
        )
    }

    fn can_start(&self) -> bool {
        false
    }

    fn upload(&self, upload: &Upload, progress: &Progress) -> Result<(), Failure> {
        let waiting = self.waiting()?;
        let name = inbox_name(&upload.name);
        let total = upload.data.len() as u64;
        progress.total.store(total, Ordering::Relaxed);
        let form = Form::new().file("file", &name, upload.data.clone(), 0..upload.data.len());
        let answer = match self.http.post_form(INBOX, &form, progress, (0, total)) {
            Err(Failure::Error(why)) => return Err(Failure::Error(self.unreachable(&why))),
            other => other?,
        };
        let json = answer.json().unwrap_or_default();
        if !answer.ok() || json["ok"].as_bool() == Some(false) {
            return Err(Failure::Error(self.refusal(&answer)));
        }
        let stored = json["name"].as_str().unwrap_or(&name);
        let mut told = tr("Sent %s to multiACE.").replace("%s", stored);
        if let Some(waiting) = waiting.filter(|waiting| waiting != stored) {
            told += " ";
            told += &tr("It replaced %s, which was waiting.").replace("%s", &waiting);
        }
        told += " ";
        told += &tr(
            "Open the multiACE preflight on the printer to match the spools and start the print.",
        );
        *self.told.lock().unwrap_or_else(|e| e.into_inner()) = told;
        Ok(())
    }

    fn uploaded(&self) -> (String, Option<String>) {
        let told = self.told.lock().unwrap_or_else(|e| e.into_inner()).clone();
        (told, Some(format!("{}{PAGE}", self.origin)))
    }
}
