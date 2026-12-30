//! "Mobile Hub": the hub phones connect to (`edge_hub`, RemoteHub.cpp),
//! held by the app while it runs. Off until the person turns it on in its
//! dialog (`ui/mobile-hub.js`), and nothing listens before. What a phone
//! is paired with, the link and its code, is only in `hub_state`'s answer,
//! for the dialog; it is written to no log.

use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};

use serde_json::{Value, json};

use super::{Session, i18n::tr, lock};

/// The calls answered here.
pub(super) const JSON: [&str; 7] = [
    "hub_state",
    "hub_asking",
    "hub_turn",
    "hub_new_link",
    "hub_decide",
    "hub_forget",
    "hub_set",
];

/// The app's hub, opened when it is first looked at or was left on.
#[derive(Default)]
pub(super) struct MobileHub {
    folder: Option<PathBuf>,
    hub: Mutex<Option<edge_hub::Hub>>,
}

impl MobileHub {
    /// `settings` is the app's own folder; the hub has one in it.
    pub(super) fn new(settings: Option<PathBuf>) -> Self {
        Self {
            folder: settings.map(|folder| folder.join("hub")),
            hub: Mutex::default(),
        }
    }

    /// Whether there is a hub to look at: one was opened before. Without
    /// one nothing is read, written or listened to.
    fn is_kept(&self) -> bool {
        (self.folder.as_ref()).is_some_and(|folder| folder.join("settings.json").is_file())
    }

    fn opened(&self) -> Result<MutexGuard<'_, Option<edge_hub::Hub>>, String> {
        let mut hub = lock(&self.hub);
        if hub.is_none() {
            let folder = (self.folder.clone())
                .ok_or("The app has no folder to keep the Mobile Hub's settings in.")?;
            // A test's hub is on this computer alone, on a port of its own.
            let (ports, reach) = if cfg!(test) {
                (edge_hub::Ports::Any, edge_hub::Reach::Here)
            } else {
                (edge_hub::Ports::Usual, edge_hub::Reach::Network)
            };
            *hub = Some(edge_hub::Hub::open(edge_hub::Config {
                folder,
                version: env!("CARGO_PKG_VERSION").into(),
                ports,
                reach,
                announce: true,
            })?);
        }
        Ok(hub)
    }

    /// When the app starts: the hub that was left on is on again.
    pub(super) fn start(&self) {
        if self.is_kept()
            && let Err(error) = self.opened()
        {
            eprintln!("The Mobile Hub did not start: {error}");
        }
    }
}

impl Session {
    /// The hub that was left on, when the app's window opens.
    pub fn start_mobile_hub(&self) {
        self.mobile_hub.start();
    }

    /// When the app ends: its connections end, and the network is told.
    pub fn stop_mobile_hub(&self) {
        *lock(&self.mobile_hub.hub) = None;
    }

    pub(super) fn mobile_hub_json(&self, name: &str, args: &Value) -> Result<Value, String> {
        let flag = |key: &str| args.get(key).and_then(Value::as_bool);
        let text = |key: &str| args.get(key).and_then(Value::as_str);
        // Asked now and then by the page, for a phone that wants in: it
        // opens nothing.
        if name == "hub_asking" {
            let hub = lock(&self.mobile_hub.hub);
            let state = hub.as_ref().map(edge_hub::Hub::state);
            return Ok(match state {
                Some(state) => json!({ "open": state["open"], "asking": state["asking"] }),
                None => json!({ "open": false, "asking": null }),
            });
        }
        let hub = self.mobile_hub.opened()?;
        let hub = hub.as_ref().ok_or("There is no Mobile Hub.")?;
        match name {
            "hub_state" => {}
            "hub_turn" => {
                let on = flag("on").ok_or("on was not given")?;
                hub.turn(on)?;
            }
            "hub_new_link" => hub.new_link(flag("forget") == Some(true))?,
            "hub_decide" => {
                let id = text("id").ok_or("id was not given")?;
                let allow = flag("allow").ok_or("allow was not given")?;
                if !hub.decide(id, allow) {
                    return Err(tr(
                        "The phone is not waiting any more. Ask again on the phone.",
                    ));
                }
            }
            "hub_forget" => hub.forget(text("key"))?,
            "hub_set" => hub.set(flag("lan_pairing"), flag("reconnect_known"), text("name"))?,
            other => return Err(format!("there is no call {other}")),
        }
        let mut state = hub.state();
        state["code"] = json!(
            (state["link"].as_str())
                .and_then(edge_hub::qr::Code::of)
                .map(|code| code.svg())
        );
        Ok(state)
    }
}

#[cfg(test)]
#[path = "mobile_hub_tests.rs"]
mod tests;
