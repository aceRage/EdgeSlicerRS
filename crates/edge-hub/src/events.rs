//! What happened on the printers (RemoteEvents.cpp, RemoteHub.cpp
//! `accept_event`, `events_json`): one event where a printer goes from one
//! state to another, in the words the apps show, and the last 200 of them
//! kept. A printer seen for the first time makes none, nor one that could
//! not be asked: what it did meanwhile is not known.
//!
//! The file is written when something happened and never otherwise.

use std::{
    collections::{HashMap, VecDeque},
    path::PathBuf,
};

use edge_devices::hosts::kept::write_whole;
use serde_json::{Value, json};

/// RemoteHub.cpp `MAX_EVENTS`.
const KEPT: usize = 200;
/// How long the same error of a printer is not told again
/// (HubEventDedupe.hpp).
const SAME_ERROR_MS: i64 = 30 * 60 * 1000;

/// A printer as an event is about it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Seen {
    pub id: String,
    pub name: String,
    pub kind: &'static str,
    /// `edge_devices::device::Reading::state`.
    pub state: String,
    pub job: String,
    /// What the printer says of itself.
    pub message: String,
    /// It is paused since a filament ran out.
    pub ran_out: bool,
}

/// What each printer was doing when it was last asked.
#[derive(Default)]
pub struct Watch(HashMap<String, Seen>);

fn is_busy(state: &str) -> bool {
    matches!(state, "printing" | "paused" | "preparing")
}

fn event(now: &Seen, kind: &str, severity: &str, title: String, text: String, job: &str) -> Value {
    json!({
        "kind": kind,
        "severity": severity,
        "title": clip(&title, 200),
        "text": clip(&text, 500),
        "job": clip(job, 200),
        "printer": { "id": now.id, "name": clip(&now.name, 128), "kind": now.kind },
    })
}

/// `text`, not longer than `most` bytes.
pub(crate) fn clip(text: &str, most: usize) -> &str {
    &text[..text.floor_char_boundary(most)]
}

impl Watch {
    /// What `now` says that is new, as an event without its number.
    pub fn look(&mut self, now: Seen) -> Option<Value> {
        let before = self.0.insert(now.id.clone(), now.clone())?;
        if before.state == now.state {
            return None;
        }
        let name = &now.name;
        // An ended print's file may be gone from the printer's answer.
        let job = if now.job.is_empty() {
            &before.job
        } else {
            &now.job
        };
        let of = if job.is_empty() {
            String::new()
        } else {
            format!(" \u{2022} {job}")
        };
        let was_busy = is_busy(&before.state);
        let say = |kind, severity, title: String, text: String| {
            Some(event(&now, kind, severity, title, text, job))
        };
        match now.state.as_str() {
            "printing" if before.state == "paused" => say(
                "resumed",
                "info",
                format!("{name} resumed"),
                format!("{name} picked the print up again{of}."),
            ),
            "printing" => say(
                "started",
                "info",
                format!("{name} started printing"),
                format!("{name} started a print{of}."),
            ),
            "paused" if now.ran_out => say(
                "runout",
                "warning",
                format!("{name} ran out of filament"),
                format!("{name} paused because it ran out of filament{of}."),
            ),
            "paused" => {
                let why = match now.message.as_str() {
                    "" => String::new(),
                    message => format!(" ({message})"),
                };
                say(
                    "paused",
                    "warning",
                    format!("{name} paused"),
                    format!("{name} paused{why}{of}."),
                )
            }
            "finished" if was_busy => say(
                "finished",
                "info",
                format!("{name} finished"),
                format!("{name} finished the print{of}."),
            ),
            // Klipper goes from a stopped print to standby by itself.
            "cancelled" | "idle" if was_busy => say(
                "cancelled",
                "info",
                format!("{name} was stopped"),
                format!("The print on {name} was cancelled{of}."),
            ),
            "error" => {
                let why = match now.message.as_str() {
                    "" => String::new(),
                    message => format!(": {message}"),
                };
                if was_busy {
                    say(
                        "failed",
                        "error",
                        format!("{name} failed"),
                        format!("{name} stopped with a failure{of}{why}"),
                    )
                } else {
                    say(
                        "error",
                        "error",
                        format!("{name} reported an error"),
                        format!("{name} reported an error{why}"),
                    )
                }
            }
            _ => None,
        }
    }

    /// Forgets the printers that are not set up any more.
    pub fn keep(&mut self, is_there: impl Fn(&str) -> bool) {
        self.0.retain(|id, _| is_there(id));
    }
}

/// The events kept, in a file of their own.
pub struct Events {
    file: Option<PathBuf>,
    all: VecDeque<Value>,
    last: u64,
}

impl Events {
    /// Those of an earlier run; none when the file is not there or cannot
    /// be read.
    pub fn open(file: PathBuf) -> Self {
        let read: Value = (std::fs::read(&file).ok())
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        let mut all: VecDeque<Value> = (read["events"].as_array().into_iter().flatten())
            .filter(|event| event["id"].is_u64())
            .cloned()
            .collect();
        all.drain(..all.len().saturating_sub(KEPT));
        let highest = (all.iter()).filter_map(|event| event["id"].as_u64()).max();
        Self {
            last: read["last_id"].as_u64().max(highest).unwrap_or(0),
            file: Some(file),
            all,
        }
    }

    pub fn last(&self) -> u64 {
        self.last
    }

    /// The one stored last, whole.
    pub fn newest(&self) -> Option<&Value> {
        self.all.back()
    }

    /// Stores an event of [`Watch::look`] under the next number. False when
    /// it says again what was just said.
    pub fn add(&mut self, mut event: Value, instance: &str, now: i64) -> bool {
        let same = |old: &Value| {
            old["kind"] == event["kind"]
                && old["printer"]["id"] == event["printer"]["id"]
                && old["text"] == event["text"]
                && now - old["time"].as_i64().unwrap_or(0) < SAME_ERROR_MS
        };
        if event["kind"] == "error" && self.all.iter().any(same) {
            return false;
        }
        self.last += 1;
        event["id"] = json!(self.last);
        event["time"] = json!(now);
        event["uid"] = json!(format!("{instance}-{}", self.last));
        event["instance"] = json!(std::process::id());
        self.all.push_back(event);
        while self.all.len() > KEPT {
            self.all.pop_front();
        }
        if let Some(file) = &self.file {
            let whole = json!({ "last_id": self.last, "events": self.all });
            // It stays in memory: the next one writes it.
            let _ = write_whole(file, whole.to_string().as_bytes(), true);
        }
        true
    }

    /// Those after `since`, as the apps ask for them.
    pub fn after(&self, since: u64, instance: &str) -> Value {
        let new = |event: &&Value| event["id"].as_u64().is_some_and(|id| id > since);
        json!({
            "events": self.all.iter().filter(new).collect::<Vec<_>>(),
            "last_id": self.last,
            "hub_instance": instance,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(state: &str) -> Seen {
        Seen {
            id: "p1".into(),
            name: "Left".into(),
            kind: "printhost",
            state: state.into(),
            job: "cube.gcode".into(),
            message: String::new(),
            ran_out: false,
        }
    }

    fn kinds(states: &[&str]) -> Vec<String> {
        let mut watch = Watch::default();
        (states.iter())
            .filter_map(|state| watch.look(seen(state)))
            .map(|event| event["kind"].as_str().unwrap().to_owned())
            .collect()
    }

    #[test]
    fn a_print_is_told_from_its_start_to_its_end() {
        assert_eq!(
            kinds(&[
                "idle",
                "preparing",
                "printing",
                "printing",
                "paused",
                "printing",
                "finished",
                "idle"
            ]),
            ["started", "paused", "resumed", "finished"]
        );
        assert_eq!(kinds(&["printing", "cancelled", "idle"]), ["cancelled"]);
        assert_eq!(kinds(&["paused", "idle"]), ["cancelled"]);
        assert_eq!(kinds(&["printing", "error"]), ["failed"]);
        assert_eq!(kinds(&["idle", "error"]), ["error"]);
        let mut watch = Watch::default();
        watch.look(seen("printing"));
        let out = Seen {
            ran_out: true,
            ..seen("paused")
        };
        let out = watch.look(out).unwrap();
        assert_eq!(
            (&out["kind"], &out["severity"], &out["title"]),
            (
                &json!("runout"),
                &json!("warning"),
                &json!("Left ran out of filament")
            )
        );
        // Seen first as it is: nothing happened that is known of.
        assert!(kinds(&["finished"]).is_empty());
        assert!(kinds(&["finished", "idle"]).is_empty());
    }

    #[test]
    fn an_event_has_the_words_and_fields_of_the_reference() {
        let mut watch = Watch::default();
        watch.look(seen("printing"));
        let done = watch.look(seen("finished")).unwrap();
        assert_eq!(
            done,
            json!({
                "kind": "finished", "severity": "info", "title": "Left finished",
                "text": "Left finished the print \u{2022} cube.gcode.", "job": "cube.gcode",
                "printer": { "id": "p1", "name": "Left", "kind": "printhost" },
            })
        );
    }

    #[test]
    fn they_are_kept_numbered_and_no_more_than_two_hundred() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("events.json");
        let mut events = Events::open(file.clone());
        let one = event(
            &seen("idle"),
            "started",
            "info",
            "a".into(),
            "b".into(),
            "c",
        );
        for at in 0..KEPT as i64 + 5 {
            assert!(events.add(one.clone(), "me", at));
        }
        let events = Events::open(file.clone());
        assert_eq!(events.last(), 205);
        let new = events.after(203, "me");
        assert_eq!(new["events"].as_array().unwrap().len(), 2);
        assert_eq!(
            (&new["last_id"], &new["hub_instance"]),
            (&json!(205), &json!("me"))
        );
        let last = &new["events"][1];
        assert_eq!(
            (&last["id"], &last["uid"], &last["time"]),
            (&json!(205), &json!("me-205"), &json!(204))
        );
        assert_eq!(
            events.after(0, "me")["events"].as_array().unwrap().len(),
            KEPT
        );
        std::fs::write(&file, b"{").unwrap();
        assert_eq!(Events::open(file).last(), 0);
    }

    #[test]
    fn the_same_error_is_not_told_again_at_once() {
        let folder = tempfile::tempdir().unwrap();
        let mut events = Events::open(folder.path().join("events.json"));
        let one = event(&seen("error"), "error", "error", "a".into(), "b".into(), "");
        assert!(events.add(one.clone(), "me", 0));
        assert!(!events.add(one.clone(), "me", 1000));
        assert!(events.add(one, "me", SAME_ERROR_MS));
    }
}
