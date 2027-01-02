//! "Spool Manager" (SpoolmanDialog.cpp): the spools of the person's own
//! Spoolman server, the filament slot each is bound to, and the weight a
//! print took off them.
//!
//! A spool is bound to a slot, not to a project: the first filament of
//! every project prints from the spool bound to "Slot 1", as in the
//! reference, which keeps this in its settings (`spoolman_bindings`).
//! Nothing else is taken over from a spool; its colour and temperatures
//! change no filament there either.
//!
//! What a print takes is reckoned as it leaves ([`Session::spools_used`]):
//! from the slice that is sent, with the densities it was sliced with, and
//! by the spools bound then. It is taken off, on a thread of its own, once
//! the print was started ([`Session::take_off_spools`]). The reference
//! reckons it from whichever plate is shown once the send is over, with
//! the densities of the presets chosen by then; for a U1 it does so before
//! the printer has answered, also where it refuses the print; and what
//! could not be taken off it only logs. Here it is said.
//!
//! A user and password in the server's address are kept with the other
//! secrets, and [`MASK`] stands for them in the settings.

use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

use serde_json::{Value, json};

use super::{Done, Session, costs, filament_of, i18n, i18n::tr, lock, prefs};
use crate::hosts::{
    UNPARSABLE,
    kept::{split_login, with_login},
    spoolman::{Spool, Spoolman, Trouble, timeouts},
};

/// The calls answered here.
pub(super) const JSON: [&str; 5] = [
    "spoolman",
    "spoolman_spools",
    "spoolman_bind",
    "spoolman_deduct",
    "spoolman_said",
];

/// The settings, by the reference's keys.
pub(super) const ENABLED: &str = "spoolman_enabled";
pub(super) const ADDRESS: &str = "spoolman_url";
pub(super) const DEDUCT: &str = "spoolman_deduct";

/// Stands for the user and password in the address that is shown.
const MASK: &str = "•••";
/// What they are kept under, with the other secrets.
const LOGIN: &str = "@spoolman-login";

/// The weights on their way to the server, and what became of those before.
#[derive(Debug, Default)]
pub(super) struct Taking(Mutex<Taken>);

#[derive(Debug, Default)]
struct Taken {
    pending: usize,
    /// What the page has not yet been told: the words, and whether
    /// something went wrong.
    said: Vec<(String, bool)>,
}

/// The grams a print takes off each spool, by the spool's number; none for
/// a filament whose density is not known.
pub(super) type Used = BTreeMap<u64, Option<f64>>;

fn slot_key(slot: usize) -> String {
    format!("slot_{slot}")
}

/// The spool bound to each slot, the slots from 0.
fn bound(kept: &BTreeMap<String, String>) -> BTreeMap<usize, u64> {
    (kept.iter())
        .filter_map(|(key, id)| {
            let slot = key.strip_prefix("slot_")?.parse().ok()?;
            Some((slot, id.parse().ok().filter(|id| *id > 0)?))
        })
        .collect()
}

/// Not switched on, or without an address.
fn unset() -> String {
    // The reference says "Preferences > Ultra", which it has no more.
    tr("Spoolman is not configured (Preferences > Printers & Network)")
}

impl Session {
    pub(super) fn spoolman_json(&self, name: &str, args: &Value) -> Result<Value, String> {
        match name {
            // Whether it is set up, and what is bound; asks nobody.
            "spoolman" => Ok(json!({
                "configured": self.spoolman_address().is_some(),
                "bound": self.bound_shown(),
            })),
            "spoolman_spools" => {
                let spools = (self.spoolman()?.spools())
                    .map_err(|trouble| tr("Connection failed: %s").replace("%s", trouble.said()))?;
                Ok(json!({
                    "spools": spools.iter().map(shown).collect::<Vec<_>>(),
                    "bound": self.bound_shown(),
                }))
            }
            "spoolman_bind" => self.spoolman_bind(args),
            "spoolman_deduct" => self.deduct_last_slice(args),
            "spoolman_said" => {
                let mut taking = lock(&self.spools.0);
                let said: Vec<Value> = (taking.said.drain(..))
                    .map(|(text, error)| json!({ "text": text, "error": error }))
                    .collect();
                Ok(json!({ "pending": taking.pending > 0, "said": said }))
            }
            other => Err(format!("there is no call named {other}")),
        }
    }

    /// `[{ slot, spool }]`, the slots from 1.
    fn bound_shown(&self) -> Value {
        let bound = bound(&lock(&self.state).store.data.spools);
        json!(
            (bound.iter())
                .map(|(slot, spool)| json!({ "slot": slot + 1, "spool": spool }))
                .collect::<Vec<_>>()
        )
    }

    /// The server's address as it is kept, while the integration is on.
    fn spoolman_address(&self) -> Option<String> {
        let state = lock(&self.state);
        let kept = &state.store.data.prefs;
        Some(prefs::text(kept, ADDRESS))
            .filter(|address| prefs::on(kept, ENABLED) && !address.trim().is_empty())
    }

    /// The server, its user and password read from where they are kept.
    fn spoolman(&self) -> Result<Spoolman, String> {
        let kept = self.spoolman_address().ok_or_else(unset)?;
        let (address, mask) = split_login(&kept);
        let login = match mask {
            Some(_) => (lock(&self.bambu.kept).host_secret(LOGIN))
                .ok()
                .flatten()
                .map(Some)
                .ok_or_else(|| {
                    tr("The password of the Spoolman server could not be read. Type its address again in Preferences.")
                })?,
            None => None,
        };
        Spoolman::new(&with_login(&address, login.as_deref()), timeouts())
    }

    /// The address as the settings keep it: its user and password, if any,
    /// go with the other secrets. One typed with [`MASK`] keeps those that
    /// are there; one without forgets them.
    pub(super) fn keep_spoolman_address(&self, typed: &str) -> Result<String, String> {
        let (address, login) = split_login(typed);
        // A password with a "/" in it is not told from the path: it is
        // not kept where it can be read.
        if address.contains('@') {
            return Err(tr(UNPARSABLE));
        }
        let had = {
            let state = lock(&self.state);
            split_login(&prefs::text(&state.store.data.prefs, ADDRESS))
                .1
                .is_some()
        };
        let masked = with_login(&address, Some(MASK));
        let secret = match login.as_deref() {
            Some(MASK) if had => return Ok(masked),
            Some(MASK) | None => None,
            Some(login) => Some(login),
        };
        if had || secret.is_some() {
            (lock(&self.bambu.kept).set_host_secret(LOGIN, secret)).map_err(|_| {
                tr("The password of the Spoolman server could not be saved: its address was left as it was.")
            })?;
        }
        Ok(if secret.is_some() { masked } else { address })
    }

    /// Binds a spool to a slot (`{ spool, slot }`, the slot from 1), or
    /// without a slot to none, which the reference has no way to do. A
    /// spool is in one slot at a time.
    fn spoolman_bind(&self, args: &Value) -> Result<Value, String> {
        let spool = (args["spool"].as_u64())
            .filter(|spool| *spool > 0)
            .ok_or("spool was not given")?;
        let slot = match &args["slot"] {
            Value::Null => None,
            slot => Some(
                (slot.as_u64())
                    .filter(|slot| (1..=256).contains(slot))
                    .ok_or("there is no such slot")? as usize,
            ),
        };
        lock(&self.state).store.change(|data| {
            let id = spool.to_string();
            data.spools.retain(|_, bound| *bound != id);
            if let Some(slot) = slot {
                data.spools.insert(slot_key(slot - 1), id);
            }
        })?;
        Ok(json!({ "bound": self.bound_shown() }))
    }

    /// What plates take off the spools bound now.
    fn used_of(&self, plates: &[(Option<u32>, Arc<Done>)]) -> Used {
        let bound = bound(&lock(&self.state).store.data.spools);
        let mut used = Used::new();
        for (_, done) in plates {
            let Ok(gcode) = &done.gcode else { continue };
            for (slot, filament) in gcode.summary.filaments.iter().enumerate() {
                // Both count from 1.
                let number = filament_of(&done.sliced, slot + 1);
                let Some(spool) = number.checked_sub(1).and_then(|slot| bound.get(&slot)) else {
                    continue;
                };
                if filament.total <= 0.0 {
                    continue;
                }
                let density = costs::of(&done.sliced.settings, "filament_density", slot)
                    .filter(|density| *density > 0.0);
                let grams = density.map(|density| filament.total * 0.001 * density);
                let sum = used.entry(*spool).or_insert(Some(0.0));
                *sum = sum.zip(grams).map(|(sum, grams)| sum + grams);
            }
        }
        used
    }

    /// What plates that are about to be sent take off the spools, if it is
    /// to be taken off.
    pub(super) fn spools_used(&self, plates: &[(Option<u32>, Arc<Done>)]) -> Used {
        if self.deducts() {
            self.used_of(plates)
        } else {
            Used::new()
        }
    }

    fn deducts(&self) -> bool {
        self.spoolman_address().is_some() && prefs::on(&lock(&self.state).store.data.prefs, DEDUCT)
    }

    /// Takes off what a print that was started uses, on a thread of its
    /// own: the send waits for nothing here. What becomes of it is told by
    /// `spoolman_said`.
    pub(super) fn take_off_spools(self: &Arc<Self>, used: Used) {
        if used.is_empty() || !self.deducts() {
            return;
        }
        lock(&self.spools.0).pending += 1;
        let session = self.clone();
        let language = lock(&self.language).clone();
        std::thread::spawn(move || {
            let said = i18n::with(language, || {
                let (done, failed) = session.take_off(&used);
                let done = (!done.is_empty()).then(|| {
                    (
                        tr("Spool Manager: deducted %1%").replace("%1%", &done),
                        false,
                    )
                });
                let failed = (!failed.is_empty()).then(|| {
                    let said = tr("Spool Manager: not deducted: %1%").replace("%1%", &failed);
                    (said, true)
                });
                done.into_iter().chain(failed)
            });
            let mut taking = lock(&session.spools.0);
            taking.said.extend(said);
            taking.pending -= 1;
        });
    }

    /// Takes the weights off: what was, and what was not and why. Nothing is
    /// tried twice, since the server may have done what it did not answer.
    fn take_off(&self, used: &Used) -> (String, String) {
        let server = self.spoolman();
        let (mut done, mut failed) = (Vec::new(), Vec::new());
        // A server that is not there is not waited for again for each.
        let mut away = None;
        for (spool, grams) in used {
            let Some(grams) = grams else {
                let why = tr("the filament has no density");
                failed.push(format!("spool #{spool} ({why})"));
                continue;
            };
            // The reference's own words, which it does not translate.
            let what = format!("{grams:.1} g -> spool #{spool}");
            let result = match (&server, &away) {
                (Err(error), _) => Err(error.clone()),
                (_, Some(why)) => Err(String::clone(why)),
                (Ok(server), None) => server.take(*spool, *grams).map_err(|trouble| {
                    let said = trouble.said().to_owned();
                    match trouble {
                        Trouble::Refused(_) => said,
                        Trouble::Unreached(_) => {
                            away = Some(said.clone());
                            said
                        }
                        Trouble::Unanswered(_) => {
                            away = Some(said.clone());
                            tr("Spoolman did not answer: look there whether it was deducted")
                        }
                    }
                }),
            };
            match result {
                Ok(()) => done.push(what),
                Err(why) => failed.push(format!("{what} ({why})")),
            }
        }
        (done.join(", "), failed.join(", "))
    }

    /// "Deduct last slice": the plate shown as it is sliced, whether or not
    /// it was sent. `{ text, error }`: the reference says "Nothing deducted.
    /// Slice a plate ..." also where the server refused.
    fn deduct_last_slice(&self, args: &Value) -> Result<Value, String> {
        if self.spoolman_address().is_none() {
            return Err(unset());
        }
        let used = match self.done(args) {
            Ok((done, plate)) => self.used_of(&[(plate, done)]),
            Err(_) => Used::new(),
        };
        if used.is_empty() {
            return Err(tr(
                "Nothing deducted. Slice a plate and bind spools to slots first.",
            ));
        }
        let (done, failed) = self.take_off(&used);
        let mut said = Vec::new();
        if !done.is_empty() {
            said.push(tr("Deducted: %1%").replace("%1%", &done));
        }
        if !failed.is_empty() {
            said.push(tr("Not deducted: %1%").replace("%1%", &failed));
        }
        Ok(json!({ "text": said.join(" · "), "error": !failed.is_empty() }))
    }
}

fn shown(spool: &Spool) -> Value {
    json!({
        "id": spool.id,
        "vendor": spool.vendor,
        "name": spool.name,
        "material": spool.material,
        "color": spool.color,
        "location": spool.location,
        "remaining": spool.remaining,
    })
}

#[cfg(test)]
mod tests;
