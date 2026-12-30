//! "Printers": every printer at a glance (PrintersPanel.cpp,
//! PrinterRowsBridge.cpp, RemoteAccess.cpp `api_printers`): the devices of
//! every printer model (`hosts::kept`), the Bambu printers added and those
//! of the signed-in account, each with what it does now.
//!
//! `all_printers` waits for no printer. It answers what each last said, and
//! has those asked again whose answer is old, each on a thread of its own,
//! so one that does not answer holds up none of the others. Nothing is asked
//! but when the page asks, which it does while it is looked at. What a
//! printer is asked, and how it is told to pause, resume or stop, is
//! Device's (`device::Devices::ask`, `device_command` with `row`).
//!
//! The reference also lists the Snapmakers it finds on the network and an
//! account's; here only the printers added by their address (the owner's
//! decision).

use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::print_host::{Chosen, connection_of};
use super::{Session, lock};
use crate::hosts;
use crate::ultranet::client::{Session as Link, State};

/// What a Bambu printer's `row` starts with; a device's is its id.
pub(super) const BAMBU: &str = "bambu:";

/// How long an answer is good for, and how long a printer that did not
/// answer is left alone.
const FRESH: Duration = Duration::from_millis(2000);
const LEFT_ALONE: Duration = Duration::from_secs(10);
/// A question longer under way than any timeout is given up.
const LOST: Duration = Duration::from_secs(120);

/// What is known of one printer.
#[derive(Default)]
pub(super) struct Known {
    /// What it was asked as (`Reach::key`): a device whose address was
    /// changed is asked anew, and an answer from the old one not kept.
    key: String,
    /// As `device_read` answers; none until it first has.
    answer: Option<Value>,
    answered: Option<Instant>,
    /// Since when it is being asked.
    asked: Option<Instant>,
}

impl Known {
    fn online(&self) -> bool {
        self.answer
            .as_ref()
            .is_some_and(|answer| answer["reading"].is_object())
    }

    /// Whether to ask it now.
    fn due(&self) -> bool {
        if self.asked.is_some_and(|since| since.elapsed() < LOST) {
            return false;
        }
        let rest = if self.online() { FRESH } else { LEFT_ALONE };
        self.answered.is_none_or(|at| at.elapsed() >= rest)
    }
}

impl Session {
    /// One of "Printers"'s print hosts by its id, of whichever model.
    pub(super) fn chosen_of_all(&self, row: &str) -> Result<Chosen, String> {
        let kept = lock(&self.hosts.kept);
        let (_, device) = kept
            .find(row)
            .ok_or("That printer is not in the list of devices any more.")?;
        Ok(Chosen {
            connection: connection_of(device),
            name: device.shown().to_owned(),
            device: Some(device.clone()),
            cloud: None,
        })
    }

    /// What an older build kept for a preset joins the list of its model,
    /// which says how the printer is talked to.
    fn find_models(&self) {
        let waiting = lock(&self.hosts.kept).waiting();
        if waiting.is_empty() {
            return;
        }
        let vendors: std::collections::BTreeSet<String> = self
            .installed()
            .iter()
            .map(|model| model.vendor.clone())
            .collect();
        for preset in waiting {
            let own = self
                .users()
                .get(edge_config::Kind::Machine, &preset)
                .and_then(|user| user.own.text("printer_model").map(str::to_owned))
                .filter(|model| !model.is_empty());
            let model = own.or_else(|| {
                vendors
                    .iter()
                    .find_map(|vendor| self.located(vendor, &preset))
                    .map(|(model, _)| model.model)
            });
            if let Some(model) = model {
                lock(&self.hosts.kept).adopt(&preset, &model);
            }
        }
    }

    /// `{ printers: [{ row, kind ("host", "bambu", "account"), name, model,
    /// address, host_label, connect, answer }] }`. `answer` is as
    /// `device_read`'s, null while the printer is asked for the first time;
    /// `waiting` then, and while it is asked after a command.
    /// `connect`: nothing is asked until the person says so, for its key is
    /// in the system's store, which may ask them, or it is a Bambu printer
    /// without a session. With `connect` the person has said so, for every
    /// print host: their keys are one entry of the store.
    pub(super) fn all_printers(&self, args: &Value) -> Result<Value, String> {
        self.find_models();
        let devices: Vec<_> = lock(&self.hosts.kept)
            .all()
            .map(|(_, device)| device.clone())
            .collect();
        let at_hand = args.get("connect").and_then(Value::as_bool) == Some(true)
            || lock(&self.bambu.kept).codes_at_hand();
        let mut rows = Vec::new();
        for device in &devices {
            let locked = (device.has_key || device.has_login) && !at_hand;
            let (answer, waiting) = if locked {
                (None, false)
            } else {
                self.look(&device.id)
            };
            rows.push(json!({
                "row": device.id,
                "kind": "host",
                "name": device.shown(),
                "model": device.printer_model,
                "address": device.print_host,
                "host_label": hosts::label_of(&device.host_type),
                "connect": locked,
                "answer": answer,
                "waiting": waiting,
            }));
        }
        // Gone from the list: forgotten.
        lock(&self.devices.board).retain(|id, _| devices.iter().any(|device| device.id == *id));
        rows.extend(self.bambu_rows()?);
        Ok(json!({ "printers": rows }))
    }

    /// What a print host last answered, and whether its next answer is
    /// waited for; has it asked again when the last is old.
    fn look(&self, id: &str) -> (Option<Value>, bool) {
        let offline = |error: String| json!({ "online": false, "said": crate::api::i18n::tr("Offline"), "error": error });
        let reach = match self
            .chosen_of_all(id)
            .and_then(|chosen| self.reach(&chosen))
        {
            Ok(reach) => reach,
            Err(error) => return (Some(offline(error)), false),
        };
        let mut board = lock(&self.devices.board);
        let known = board.entry(id.to_owned()).or_default();
        if known.key != reach.key {
            *known = Known {
                key: reach.key.clone(),
                ..Known::default()
            };
        }
        let answer = known.answer.clone();
        let waiting = known.answered.is_none();
        if known.due() {
            // What it has is asked again after it was away.
            let refresh = !known.online();
            let since = Instant::now();
            known.asked = Some(since);
            let devices = Arc::clone(&self.devices);
            let (id, key) = (id.to_owned(), reach.key.clone());
            std::thread::spawn(move || {
                let answer = devices.ask(reach, refresh);
                let mut board = lock(&devices.board);
                if let Some(known) = board.get_mut(&id)
                    && known.key == key
                    && known.asked == Some(since)
                {
                    known.answer = Some(answer);
                    known.answered = Some(Instant::now());
                    known.asked = None;
                }
            });
        }
        (answer, waiting)
    }

    /// A printer was told something: what it said before is old, and an
    /// answer on its way may be from before.
    pub(super) fn told(&self, row: &str) {
        if let Some(known) = lock(&self.devices.board).get_mut(row) {
            known.answered = None;
            known.asked = None;
        }
    }

    /// The Bambu printers added, then the account's others. UltraNet holds
    /// one printer's session at a time (ULTRANET_BRIDGE.md section 5), so
    /// only that one is live; of an account's printer the rest is what the
    /// account last said.
    fn bambu_rows(&self) -> Result<Vec<Value>, String> {
        let listed = self.bambu_printers()?;
        let account = listed["account_printers"].as_array();
        let said_by_account = |dev_id: &Value| {
            account
                .into_iter()
                .flatten()
                .find(|printer| printer["dev_id"] == *dev_id)
                .map(|printer| json!({ "online": printer["online"], "task_status": printer["task_status"] }))
        };
        let running = self.bambu.client.state() == State::Running;
        let mut rows = Vec::new();
        for printer in listed["printers"].as_array().into_iter().flatten() {
            let dev_id = printer["dev_id"].as_str().unwrap_or_default();
            let row = format!("{BAMBU}{dev_id}");
            let session = self.bambu.client.remote(dev_id).session;
            let connecting = running && matches!(session, Link::Connecting);
            let connected = running && matches!(session, Link::Connected);
            // The one selected is dialled by itself, as on Device: not
            // where that would start a bridge that is absent or ask the
            // system's store.
            let dial = !connected
                && !connecting
                && printer["selected"] == true
                && printer["has_access_code"] == true
                && listed["secrets"]["at_hand"] == true
                && listed["bridge"]["state"] != "absent";
            let answer = if connected {
                Some(
                    self.devices
                        .answer(self.found(&json!({ "row": row })), true),
                )
            } else {
                None
            };
            rows.push(json!({
                "row": row,
                "kind": "bambu",
                "dev_id": dev_id,
                "name": printer["name"],
                "model": printer["model_name"],
                "address": printer["ip"],
                "connect": !connected && !connecting,
                "connecting": connecting,
                "dial": dial,
                "failed": running && matches!(session, Link::Failed(_)),
                // To be dialled again (`bambu_state` with `redial`).
                "lost": running && matches!(session, Link::Lost),
                "account": said_by_account(&printer["dev_id"]),
                "answer": answer,
            }));
        }
        for printer in account.into_iter().flatten() {
            if printer["added"] == true {
                continue;
            }
            rows.push(json!({
                "row": format!("{BAMBU}{}", printer["dev_id"].as_str().unwrap_or_default()),
                "kind": "account",
                "name": printer["name"],
                "model": printer["model_name"],
                "address": "",
                "connect": false,
                "account": said_by_account(&printer["dev_id"]),
                "answer": null,
            }));
        }
        Ok(rows)
    }
}

#[cfg(test)]
#[path = "all_printers_tests.rs"]
mod tests;
