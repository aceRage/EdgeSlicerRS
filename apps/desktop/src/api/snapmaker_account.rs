//! The Snapmaker account: "Log in to Snapmaker Account...", who is signed
//! in, "Log out of Snapmaker Account" (MainFrame.cpp l.3826-3831), and the
//! account's printers.
//!
//! The sign-in page is a window of its own (main.rs), which hands the token
//! here through [`Session::snapmaker_token`], never through a call of the
//! page's. The token stays on the Rust side, in `crate::secrets` alone: no
//! answer here holds it.
//!
//! Nothing is asked of Snapmaker before the person presses the sign-in, and
//! nothing once they have signed out.
//!
//! **Differs**: the reference keeps the web session's cookies and signs in
//! from them quietly at each start (SnapmakerSilentLogin.hpp). Here the
//! window's session goes with the window, the token is kept in the system's
//! store, and it is read only when the person does something with the
//! account, or opens Device once the store is at hand.

use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
};

use serde_json::{Value, json};

use url::Url;

use super::{Session, bambu_account::Opener, lock};
use crate::api::i18n::tr;
use crate::hosts::{Address, Http, kept::write_whole, snapmaker::is_u1};
use crate::snapmaker::{
    account::{self, CloudPrinter, Region, Sites, User},
    broker::{Broker, Printer, Trust},
    send::{self, SnapmakerCloud},
    service::{CERTIFICATE_OVER, Service, Timeouts, Trouble},
};
use crate::ultranet::callback::{self, Callback, Way};

/// The calls answered here.
pub(super) const JSON: [&str; 4] = [
    "snapmaker_account",
    "snapmaker_account_sign_in",
    "snapmaker_account_sign_out",
    "snapmaker_account_refresh",
];

/// One of the account's printers, where a device is named: this and its
/// `deviceId`.
pub(super) const CLOUD: &str = "snapmaker:";

/// The token's id in `crate::secrets`. No serial begins with `@`.
const TOKEN_ID: &str = "@snapmaker-account";
/// Who is signed in and the account's printers, without the token.
pub(super) const FILE: &str = "snapmaker_account.json";

const REFUSED: &str = "Snapmaker sign-in didn't complete, so you are still signed out of your Snapmaker account. Snapmaker's sign-in service may be having problems; please try again later.";
const UNREACHED: &str = "Snapmaker sign-in didn't complete: Snapmaker's sign-in service could not be reached. Please check the connection and try again later.";

/// Where a sign-in stands.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Phase {
    #[default]
    Idle,
    /// The sign-in window is open.
    Window,
    /// The service is asked.
    Working,
}

#[derive(Default)]
struct State {
    phase: Phase,
    said: Option<String>,
    /// The last site the sign-in window did not show.
    refused: Option<String>,
    opener: Option<Opener>,
    /// Opens the sign-in page in the system's browser, and what waits for
    /// the token there.
    browser: Option<Opener>,
    callback: Option<Callback>,
    region: Region,
    user: Option<User>,
    printers: Vec<CloudPrinter>,
    /// The way to the printers; another for each sign-in.
    broker: Arc<Broker>,
    /// Counts sign-ins and sign-outs: an answer to a question from before
    /// one is dropped (GUI_App.cpp `m_sm_signin_gen`).
    turn: u64,
}

impl State {
    /// One of the account's printers.
    fn bound(&self, id: &str) -> Result<&CloudPrinter, String> {
        if self.user.is_none() {
            return Err(tr("Login information expired. Please login again."));
        }
        (self.printers.iter().find(|printer| printer.id == id))
            .ok_or_else(|| "This printer is not bound to the Snapmaker account any more.".into())
    }
}

/// The account as the app keeps it.
pub(super) struct Snapmaker {
    state: Mutex<State>,
    path: Option<PathBuf>,
    /// A stand-in for the account's side (`account::OVERRIDE`).
    stand_in: Option<String>,
    timeouts: Timeouts,
    /// Whose certificates a broker's own may be from.
    pub(super) trust: Trust,
}

impl Snapmaker {
    /// The account kept in `settings`; the token is not read.
    pub(super) fn open(settings: Option<PathBuf>) -> Self {
        let path = settings.map(|dir| dir.join(FILE));
        let kept: Value = (path.as_deref())
            .and_then(|path| std::fs::read_to_string(path).ok())
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        let user = User::read(&kept["user"]);
        let printers = match &user {
            Some(_) => (kept["printers"].as_array().into_iter().flatten())
                .filter_map(CloudPrinter::read)
                .collect(),
            None => Vec::new(),
        };
        Self {
            state: Mutex::new(State {
                region: (kept["region"].as_str().and_then(Region::of)).unwrap_or_default(),
                user,
                printers,
                ..State::default()
            }),
            path,
            stand_in: std::env::var(account::OVERRIDE).ok(),
            timeouts: Timeouts::default(),
            trust: Trust::default(),
        }
    }

    #[cfg(test)]
    pub(super) fn with_stand_in(settings: Option<PathBuf>, base: &str, timeouts: Timeouts) -> Self {
        Self {
            stand_in: Some(base.to_owned()),
            timeouts,
            ..Self::open(settings)
        }
    }

    fn service(&self, region: Region) -> Result<Service, String> {
        Ok(Service {
            sites: Sites::or_stand_in(region, self.stand_in.as_deref())?,
            timeouts: self.timeouts,
        })
    }

    fn keep(&self, state: &State) -> Result<(), String> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        let kept = json!({
            "region": state.region.id(),
            "user": state.user.as_ref().map(User::json),
            "printers": state.printers.iter().map(CloudPrinter::json).collect::<Vec<_>>(),
        });
        let write = || {
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            // For the person alone: it holds serials.
            write_whole(path, format!("{kept:#}").as_bytes(), true)
        };
        write().map_err(|error| format!("{FILE} could not be written ({}).", error.kind()))
    }
}

impl Session {
    /// The window that shows Snapmaker's sign-in page (main.rs gives it).
    pub fn set_snapmaker_window(&self, opener: Opener) {
        lock(&self.snapmaker.state).opener = Some(opener);
    }

    /// The way into the system's browser (main.rs gives it).
    pub fn set_snapmaker_browser(&self, opener: Opener) {
        lock(&self.snapmaker.state).browser = Some(opener);
    }

    /// The sign-in page's address for the system's browser, where the
    /// person's passkeys and passwords are. The page takes a `redirect` and
    /// goes there with the token in the end; it lets that be this computer.
    ///
    /// **Differs**: the reference signs in within its own window alone.
    pub fn snapmaker_browser_page(self: &Arc<Self>, page: &Url) -> Result<Url, String> {
        let mut state = lock(&self.snapmaker.state);
        if !state.callback.as_ref().is_some_and(Callback::open) {
            let session = Arc::downgrade(self);
            let way = Way {
                account: "Snapmaker",
                key: "token",
                path: Some(callback::secret()),
            };
            let started = Callback::start_for(0, way, move |token| {
                let Some(session) = session.upgrade() else {
                    return false;
                };
                session.snapmaker_token(token);
                let state = lock(&session.snapmaker.state);
                if let Some(callback) = &state.callback {
                    callback.done();
                }
                state.user.is_some()
            })
            .map_err(|error| {
                format!(
                    "The browser's answer could not be waited for ({}).",
                    error.kind()
                )
            })?;
            state.callback = Some(started);
        }
        let callback = state.callback.as_ref().expect("made above");
        callback.arm();
        let mut page = page.clone();
        page.query_pairs_mut()
            .append_pair("redirect", &callback.address());
        Ok(page)
    }

    pub(super) fn snapmaker_account_json(&self, name: &str, args: &Value) -> Result<Value, String> {
        match name {
            "snapmaker_account" => {}
            "snapmaker_account_sign_in" => self.snapmaker_sign_in(args)?,
            "snapmaker_account_sign_out" => self.snapmaker_sign_out()?,
            "snapmaker_account_refresh" => self.snapmaker_refresh(),
            other => return Err(format!("there is no call named {other}")),
        }
        self.snapmaker_status(args)
    }

    /// `{ for_u1, signed_in, name, region, phase, said, can_sign_in,
    /// browser (it is waited for), at_hand, printers: [{ id, name, sn, online, by_address }] }`: who,
    /// never the token. `for_u1`: the project's printer is a U1;
    /// `by_address`: the name of the device added by hand that is at the
    /// same address.
    fn snapmaker_status(&self, args: &Value) -> Result<Value, String> {
        let printer = self.printer(args)?;
        let for_u1 = printer.as_ref().is_some_and(|p| is_u1(&p.model()));
        let devices: Vec<(String, String)> = match &printer {
            Some(printer) if for_u1 => {
                let key = crate::hosts::kept::model_key(&printer.model(), &printer.name);
                (lock(&self.hosts.kept).devices(&key).iter())
                    .filter_map(|device| {
                        let address = Address::parse(&device.print_host).ok()?;
                        Some((address.host, device.shown().to_owned()))
                    })
                    .collect()
            }
            _ => Vec::new(),
        };
        let at_hand = lock(&self.bambu.kept).codes_at_hand();
        let mut state = lock(&self.snapmaker.state);
        // Found out while a printer was asked something.
        if state.user.is_some() && state.broker.refused() {
            self.snapmaker_ended(&mut state);
        }
        // Nobody came back from the browser.
        if state.phase == Phase::Window && !state.callback.as_ref().is_none_or(Callback::open) {
            state.phase = Phase::Idle;
            state.callback = None;
        }
        let printers: Vec<Value> = (state.printers.iter())
            .map(|printer| {
                let by_address = (devices.iter())
                    .find(|(host, _)| !printer.ip.is_empty() && *host == printer.ip)
                    .map(|(_, shown)| shown);
                json!({
                    "id": printer.id, "name": printer.name, "sn": printer.sn,
                    "online": printer.online, "by_address": by_address,
                })
            })
            .collect();
        Ok(json!({
            "for_u1": for_u1,
            "signed_in": state.user.is_some(),
            "name": state.user.as_ref().map(|user| &user.name),
            "region": state.region.id(),
            "phase": match state.phase {
                Phase::Idle => "idle",
                Phase::Window => "window",
                Phase::Working => "working",
            },
            "said": state.said,
            "can_sign_in": state.opener.is_some(),
            "browser": state.phase == Phase::Window && state.callback.is_some(),
            "at_hand": at_hand,
            "printers": printers,
        }))
    }

    /// The window opened on the sign-in page of `region`.
    fn snapmaker_sign_in(&self, args: &Value) -> Result<(), String> {
        let (browser, opener, page) = {
            let mut state = lock(&self.snapmaker.state);
            let opener = state.opener.clone().ok_or(
                "Signing in to Snapmaker needs the app's own window; it cannot be done from a browser.",
            )?;
            if state.phase == Phase::Working || state.user.is_some() {
                return Ok(());
            }
            if state.phase == Phase::Idle {
                state.callback = None;
                if let Some(region) = args["region"].as_str() {
                    state.region = Region::of(region).ok_or("There is no such region.")?;
                }
                state.said = None;
                state.refused = None;
            }
            let page = self.snapmaker.service(state.region)?.sites.page;
            state.phase = Phase::Window;
            // China's page is not known to hand a sign-in to a browser back.
            let window = args["window"] == true || state.region == Region::China;
            if window {
                state.callback = None;
            }
            (state.browser.clone().filter(|_| !window), opener, page)
        };
        if let Some(browser) = browser {
            if browser(&page).is_ok() {
                return Ok(());
            }
            // None opened: the app's own window.
            lock(&self.snapmaker.state).callback = None;
        }
        opener(&page).inspect_err(|_| lock(&self.snapmaker.state).phase = Phase::Idle)
    }

    /// The sign-in window is gone; without a token nothing has changed. A
    /// site it did not show is said now, not before: it may have been a
    /// frame in a page that did without it.
    pub fn snapmaker_window_closed(&self) {
        let mut state = lock(&self.snapmaker.state);
        if state.phase == Phase::Window {
            state.phase = Phase::Idle;
            state.said = state.refused.take().map(|host| {
                format!("You are still signed out. The sign-in window did not open {host}: it shows the sign-in pages of Snapmaker, Google, Apple, Facebook and GitHub only.")
            });
        }
    }

    /// The sign-in page went to another site, which its window does not
    /// show.
    pub fn snapmaker_refused(&self, host: &str) {
        let mut state = lock(&self.snapmaker.state);
        if state.phase == Phase::Window {
            state.refused = (!host.is_empty()).then(|| host.to_owned());
        }
    }

    /// The token the sign-in window was given: looked up, kept, and the
    /// account's printers asked for. Blocks: called on a thread of its own.
    pub fn snapmaker_token(&self, token: &str) {
        let language = lock(&self.language).clone();
        super::i18n::with(language, || self.snapmaker_signed_in(token));
    }

    fn snapmaker_signed_in(&self, token: &str) {
        let (turn, region) = {
            let mut state = lock(&self.snapmaker.state);
            // One token for one window opened.
            if state.phase != Phase::Window {
                return;
            }
            state.phase = Phase::Working;
            state.said = None;
            state.turn += 1;
            (state.turn, state.region)
        };
        let looked_up = match self.snapmaker.service(region) {
            Ok(service) => service.user(token),
            Err(said) => Err(Trouble::Said(said)),
        };
        let failed = match looked_up {
            Ok(user) => {
                // Held through both, so that a sign-out meanwhile finds
                // either all of it or none.
                let mut state = lock(&self.snapmaker.state);
                if state.turn != turn {
                    return;
                }
                match self.keep_snapmaker_token(Some((region, token))) {
                    Ok(()) => {
                        state.user = Some(user);
                        state.printers = Vec::new();
                        state.said = self.snapmaker.keep(&state).err();
                        drop(state);
                        self.ask_snapmaker_printers(turn, region, token);
                        return;
                    }
                    Err(said) => said,
                }
            }
            Err(Trouble::Unreachable) => tr(UNREACHED),
            Err(Trouble::Ended) => tr(REFUSED),
            Err(Trouble::Certificate) => format!("{}\n{CERTIFICATE_OVER}", tr(REFUSED)),
            Err(Trouble::Said(said)) => format!("{}\n{said}", tr(REFUSED)),
        };
        let mut state = lock(&self.snapmaker.state);
        if state.turn == turn {
            state.phase = Phase::Idle;
            state.said = Some(failed);
        }
    }

    /// The account's printers asked for; the phase ends with it.
    fn ask_snapmaker_printers(&self, turn: u64, region: Region, token: &str) {
        let answer = match self.snapmaker.service(region) {
            Ok(service) => service.printers(token),
            Err(said) => Err(Trouble::Said(said)),
        };
        let mut state = lock(&self.snapmaker.state);
        if state.turn != turn {
            return;
        }
        state.phase = Phase::Idle;
        match answer {
            Ok(printers) => {
                state.printers = printers;
                state.said = self.snapmaker.keep(&state).err();
            }
            Err(Trouble::Ended) => self.snapmaker_ended(&mut state),
            Err(trouble) => {
                state.said = Some(match trouble {
                    Trouble::Said(said) => said,
                    _ => "Snapmaker's service could not be reached.".into(),
                });
                // Not known to be online any more.
                for printer in &mut state.printers {
                    printer.online = false;
                }
            }
        }
    }

    /// The service no longer takes the token: signed out, and said.
    fn snapmaker_ended(&self, state: &mut State) {
        let forgotten = self.keep_snapmaker_token(None);
        let kept = self.forget_snapmaker(state);
        state.said = Some(match forgotten.and(kept) {
            Ok(()) => tr("Login information expired. Please login again."),
            Err(why) => why,
        });
    }

    fn forget_snapmaker(&self, state: &mut State) -> Result<(), String> {
        state.turn += 1;
        state.phase = Phase::Idle;
        state.user = None;
        state.printers = Vec::new();
        state.broker.end();
        state.broker = Arc::new(Broker::trusting(self.snapmaker.trust.clone()));
        self.snapmaker.keep(state)
    }

    /// The person looks at one of the account's printers, or presses "Try
    /// again": no wait after a failure is kept to.
    pub(super) fn snapmaker_afresh(&self, id: &str) {
        let known = {
            let state = lock(&self.snapmaker.state);
            (state.bound(id).ok()).map(|printer| (state.broker.clone(), printer.sn.clone()))
        };
        if let Some((broker, serial)) = known {
            broker.afresh(&serial);
        }
    }

    /// What one of the account's printers is called.
    pub(super) fn snapmaker_name(&self, id: &str) -> Result<String, String> {
        let state = lock(&self.snapmaker.state);
        Ok(state.bound(id)?.shown().to_owned())
    }

    /// One of the account's printers, to send a print to. Reads the token.
    pub(super) fn snapmaker_host(&self, id: &str) -> Result<SnapmakerCloud, String> {
        let (http, _) = self.snapmaker_printer(id)?;
        let region = lock(&self.snapmaker.state).region;
        let token = (self.snapmaker_token_kept(region)?)
            .ok_or_else(|| tr("Login information expired. Please login again."))?;
        Ok(SnapmakerCloud {
            lan: send::lan(http),
            service: self.snapmaker.service(region)?,
            token,
            id: id.to_owned(),
        })
    }

    /// One of the account's printers, asked through the account's broker, and
    /// its name. Reads the token where the way there is not known yet.
    pub(super) fn snapmaker_printer(&self, id: &str) -> Result<(Http, String), String> {
        let (region, broker, printer) = {
            let state = lock(&self.snapmaker.state);
            (state.region, state.broker.clone(), state.bound(id)?.clone())
        };
        let token = match broker.stands_for(&printer.sn) {
            true => None,
            false => Some(self.snapmaker_token_kept(region)?),
        };
        let service = self.snapmaker.service(region)?;
        let token = Arc::new(move || match &token {
            Some(token) => token.clone().ok_or(Trouble::Ended),
            // The way known a moment ago is over: the next question has the
            // token with it.
            None => Err(Trouble::Unreachable),
        });
        let name = printer.shown().to_owned();
        let (asked, with, id, sn) = (
            service.clone(),
            token.clone(),
            printer.id,
            printer.sn.clone(),
        );
        let way = Printer {
            broker,
            source: Arc::new(move || service.broker(&token()?)),
            allow: Arc::new(move |pass| asked.allow(&with()?, pass, &id, &sn)),
            serial: printer.sn,
        };
        Ok((Http::over(Arc::new(way), self.hosts.timeouts), name))
    }

    /// The account's printers asked for again. Reads the token.
    fn snapmaker_refresh(&self) {
        let (turn, region) = {
            let mut state = lock(&self.snapmaker.state);
            if state.user.is_none() || state.phase != Phase::Idle {
                return;
            }
            state.phase = Phase::Working;
            (state.turn, state.region)
        };
        let token = self.snapmaker_token_kept(region);
        if let Ok(Some(token)) = &token {
            self.ask_snapmaker_printers(turn, region, token);
            return;
        }
        let mut state = lock(&self.snapmaker.state);
        if state.turn != turn {
            return;
        }
        state.phase = Phase::Idle;
        match token {
            Err(why) => state.said = Some(why),
            // Listed as signed in, but no token there for the region.
            _ => self.snapmaker_ended(&mut state),
        }
    }

    /// "Log out of Snapmaker Account": the token out of the store first (if
    /// that fails the person is told, and is still signed in), then ended
    /// at the service, which nothing here waits for.
    fn snapmaker_sign_out(&self) -> Result<(), String> {
        // While there is still a way to them.
        self.devices.monitors.end_far();
        let mut state = lock(&self.snapmaker.state);
        let region = state.region;
        let token = self.snapmaker_token_kept(region).ok().flatten();
        self.keep_snapmaker_token(None)?;
        state.said = None;
        self.forget_snapmaker(&mut state)?;
        drop(state);
        if let Some(token) = token {
            let service = self.snapmaker.service(region)?;
            std::thread::spawn(move || {
                let _ = service.revoke(&token);
            });
        }
        Ok(())
    }

    /// The token kept, with the region it is of: one of another region is
    /// never sent to this one's service.
    fn snapmaker_token_kept(&self, region: Region) -> Result<Option<String>, String> {
        let held = (lock(&self.bambu.kept).host_secret(TOKEN_ID))
            .map_err(|_| "The Snapmaker sign-in could not be read from where it is kept.")?;
        Ok(held.and_then(|held| {
            let (of, token) = held.split_once(' ')?;
            (of == region.id() && account::token_ok(token)).then(|| token.to_owned())
        }))
    }

    fn keep_snapmaker_token(&self, token: Option<(Region, &str)>) -> Result<(), String> {
        let secret = token.map(|(region, token)| format!("{} {token}", region.id()));
        (lock(&self.bambu.kept).set_host_secret(TOKEN_ID, secret.as_deref())).map_err(|_| {
            match token {
                Some(_) => "The Snapmaker sign-in could not be kept, so you are still signed out.",
                None => {
                    "The Snapmaker sign-in could not be removed from where it is kept; try again."
                }
            }
            .into()
        })
    }
}

#[cfg(test)]
#[path = "snapmaker_account_tests.rs"]
mod tests;
