//! "Mobile Hub": the hub phones connect to (`edge_hub`, RemoteHub.cpp),
//! held by the app while it runs. Off until the person turns it on in its
//! dialog (`ui/mobile-hub.js`), and nothing listens before. What a phone
//! is paired with, the link and its code, is only in `hub_state`'s answer,
//! for the dialog; it is written to no log.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, Weak};

use serde_json::{Value, json};

use edge_devices::desk::{Desk, Found};
use edge_hub::printers::{Hide, Listed, Printers};

use super::{Session, all_printers::BAMBU, i18n::tr, lock};
use crate::ultranet::client::Session as Link;

/// The calls answered here.
pub(super) const JSON: [&str; 8] = [
    "hub_state",
    "hub_asking",
    "hub_turn",
    "hub_new_link",
    "hub_decide",
    "hub_forget",
    "hub_set",
    "hub_notify",
    "hub_remote",
];

/// The app's hub, opened when it is first looked at or was left on.
#[derive(Default)]
pub(super) struct MobileHub {
    folder: Option<PathBuf>,
    hub: Mutex<Option<edge_hub::Hub>>,
    /// The session, whose printers the phones are shown.
    session: Arc<OnceLock<Weak<Session>>>,
}

/// The app's printers for the phones: those of "Printers"
/// (`all_printers`), through the same connections.
struct Shown {
    session: Arc<OnceLock<Weak<Session>>>,
    /// Makes what stands for a Bambu Lab printer's serial number.
    hide: OnceLock<Hide>,
}

impl Shown {
    fn session(&self) -> Option<Arc<Session>> {
        self.session.get()?.upgrade()
    }
}

impl Printers for Shown {
    fn hide(&self, hide: Hide) {
        let _ = self.hide.set(hide);
    }

    fn list(&self) -> Vec<Listed> {
        let (Some(session), Some(hide)) = (self.session(), self.hide.get()) else {
            return Vec::new();
        };
        let mut out: Vec<Listed> = (lock(&session.hosts.kept).all())
            .map(|(_, device)| Listed::of(device))
            .collect();
        // One that has a session is live; the account's others only say so
        // in the app.
        let listed = session.bambu_printers().unwrap_or_default();
        for printer in listed["printers"].as_array().into_iter().flatten() {
            let text = |key: &str| printer[key].as_str().unwrap_or_default().to_owned();
            out.push(Listed {
                id: hide.id("bambu", &text("dev_id")),
                name: text("name"),
                model: text("model_name"),
                kind: "bambu",
                ip: text("ip"),
                at: text("ip"),
                serial: text("dev_id"),
            });
        }
        out
    }

    fn found(&self, _: &Desk, id: &str) -> Result<Option<Found>, String> {
        let session = self.session().ok_or("The app is closing.")?;
        if !id.starts_with("bambu-") {
            // The system may ask the person before it hands out a key, and
            // nobody is asked for a phone's sake.
            let chosen = session.chosen_of_all(id)?;
            let locked = (chosen.device.as_ref()).is_some_and(|d| d.has_key || d.has_login);
            if locked && !lock(&session.bambu.kept).codes_at_hand() {
                return Err(
                    "Open \"Printers\" in the app first: this printer's key is locked.".into(),
                );
            }
            return session.devices.page(session.reach(&chosen)?);
        }
        let hide = self.hide.get().ok_or("no such printer")?;
        let dev_id = (lock(&session.bambu.kept).printers.iter())
            .map(|printer| printer.dev_id.clone())
            .find(|dev_id| hide.id("bambu", dev_id) == id)
            .ok_or("no such printer")?;
        // UltraNet holds one printer's session at a time, which is the
        // app's to choose.
        if !matches!(
            session.bambu.client.remote(&dev_id).session,
            Link::Connected
        ) {
            return Err("The app is not connected to this printer.".into());
        }
        session.found(&json!({ "row": format!("{BAMBU}{dev_id}") }))
    }
}

impl MobileHub {
    /// `settings` is the app's own folder; the hub has one in it.
    pub(super) fn new(settings: Option<PathBuf>) -> Self {
        Self {
            folder: settings.map(|folder| folder.join("hub")),
            hub: Mutex::default(),
            session: Arc::default(),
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
                printers: Arc::new(Shown {
                    session: self.session.clone(),
                    hide: OnceLock::new(),
                }),
                control: None,
                tailscale: None,
                // A test tells nobody.
                push: (!cfg!(test)).then(|| edge_hub::PUSH_SERVICE.to_owned()),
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
    /// The hub's phones are shown this session's printers.
    pub fn share_printers(self: &Arc<Self>) {
        let _ = self.mobile_hub.session.set(Arc::downgrade(self));
    }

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
            // None looks once more at how it stands.
            "hub_remote" => hub.remote(flag("on"))?,
            "hub_set" => hub.set(flag("lan_pairing"), flag("reconnect_known"), text("name"))?,
            "hub_notify" => hub.notify(flag("on").ok_or("on was not given")?)?,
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
