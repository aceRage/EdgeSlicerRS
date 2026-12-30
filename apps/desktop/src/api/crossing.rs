//! What is asked before a plate whose paths cross leaves the app
//! (`edge_engine::Conflict`): printed, or written to a file that goes to a
//! printer. On purpose not as the reference, whose window shows the
//! conflict in red and prints all the same: the nozzle may run into what is
//! already printed, so the owner wants it asked, with Cancel the default.
//!
//! The question is asked here, in [`Session::call`], so no way out can
//! forget it: each of [`WAYS_OUT`] answers `{ crossing }`, with nothing
//! sent or written, until it is called with `crossing` the number of the
//! very slice that was asked about. Another slice has another number and is
//! asked about anew.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::{Value, json};

use super::i18n::tr;
use super::{Done, Session, lock, slot};

/// The calls a slice leaves the app by.
const WAYS_OUT: [&str; 7] = [
    "export",
    "export_sliced",
    "bambu_connect_send",
    "bambu_send",
    "bambu_store",
    "multiace_review",
    "print_send",
];

/// A number no other slice of this run has.
pub(super) fn next_slice() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// The tower's name in a conflict (`edge_engine::Conflict::first`).
const TOWER: &str = "WipeTower";

impl Session {
    /// The question a way out is answered with; none where there is nothing
    /// to ask, or it was answered for these slices.
    pub(super) fn crossing_first(&self, name: &str, args: &Value) -> Option<Value> {
        // Only a name or an "is it there" asked for: nothing leaves.
        let only_asks = ["suggest", "probe"]
            .iter()
            .any(|key| args.get(key).and_then(Value::as_bool) == Some(true));
        if !WAYS_OUT.contains(&name) || only_asks {
            return None;
        }
        self.crossing(args)
            .filter(|crossing| args.get("crossing") != Some(&crossing["slice"]))
    }

    /// Where the paths of the plate shown (the one named, or with `all`
    /// every plate sliced) cross: `{ slice, title, plates: [{ plate, between,
    /// at }], text, ok, cancel }`, `slice` what a way out is told once the
    /// person goes on; none where they do not.
    pub(super) fn crossing(&self, args: &Value) -> Option<Value> {
        let done: Vec<(Option<u32>, Arc<Done>)> = {
            let state = lock(&self.state);
            let project = &state.projects[state.target(args).ok()?];
            let plates = if args.get("all").and_then(Value::as_bool) == Some(true) {
                project.sliceable()
            } else {
                let named = args.get("plate").and_then(Value::as_u64);
                vec![named.map_or(project.plate, |plate| u32::try_from(plate).ok())]
            };
            (plates.into_iter())
                .filter_map(|plate| Some((plate, project.results.get(&slot(plate))?.clone())))
                .collect()
        };
        let crossed: Vec<_> = (done.iter())
            .filter_map(|(plate, done)| Some((plate, done, done.sliced.conflict.as_ref()?)))
            .collect();
        if crossed.is_empty() {
            return None;
        }
        let name = |name: &str| match name {
            TOWER => tr("Prime Tower"),
            name => name.to_owned(),
        };
        let numbers: Vec<String> = (crossed.iter())
            .map(|(_, done, _)| done.number.to_string())
            .collect();
        Some(json!({
            "slice": numbers.join("-"),
            "title": tr("Paths cross on this plate"),
            "plates": crossed.iter().map(|(plate, _, conflict)| json!({
                "plate": plate,
                "between": [name(&conflict.first), name(&conflict.second)],
                "at": tr("Layer %d, %.2lf mm up")
                    .replacen("%d", &conflict.layer.to_string(), 1)
                    .replacen("%.2lf", &format!("{:.2}", conflict.height), 1),
            })).collect::<Vec<_>>(),
            "text": tr("The nozzle may hit what is already printed. Move them apart and slice again, or press OK to go on all the same."),
            "ok": tr("OK"),
            "cancel": tr("Cancel"),
        }))
    }
}

#[cfg(test)]
mod tests;
