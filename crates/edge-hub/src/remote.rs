//! Reaching the hub from outside the network, through the person's own
//! Tailscale (RemoteHub.cpp `set_remote`): `tailscale serve` publishes it
//! to the devices signed in to the same account and to nobody else. Off
//! until it is turned on; until then nothing is run and nothing asked.
//!
//! Never Tailscale Funnel, which would open the hub to the internet: where
//! that is on for the address, the hub is not published, and what comes in
//! that way is refused.
//!
//! What Tailscale sends on comes from this computer itself, with headers
//! that say whose it is. It takes such headers away from what it is sent, so
//! they are believed there and nowhere else ([`Remote::enter`]).

use std::{
    io::Read,
    net::IpAddr,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Mutex, MutexGuard, PoisonError,
        mpsc::{RecvTimeoutError, Sender, channel},
    },
    time::{Duration, Instant},
};

use edge_devices::{hosts::kept::write_whole, test_mode};
use serde_json::{Value, json};

use crate::http::Request;

/// How it stands (`RemoteAccessState`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum State {
    #[default]
    Off,
    /// Turned on, and being looked at.
    Looking,
    NotInstalled,
    NotSignedIn,
    NotRunning,
    NoAnswer,
    /// Certificates, or Serve itself, are not turned on for the network.
    HttpsOff,
    /// Tailscale serves something else at the address.
    Taken,
    /// Funnel is on for it.
    Open,
    Serving,
    Error,
}

impl State {
    pub fn word(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Looking => "looking",
            Self::NotInstalled => "not_installed",
            Self::NotSignedIn => "not_signed_in",
            Self::NotRunning => "not_running",
            Self::NoAnswer => "no_answer",
            Self::HttpsOff => "https_off",
            Self::Taken => "taken",
            Self::Open => "funnel",
            Self::Serving => "serving",
            Self::Error => "error",
        }
    }
}

/// How it stands, in words for the person at this computer.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Standing {
    pub state: State,
    pub message: String,
    /// A page that helps: the button's words and its address.
    pub action: Option<(&'static str, String)>,
}

impl Standing {
    fn new(state: State, message: impl Into<String>) -> Self {
        Self {
            state,
            message: message.into(),
            action: None,
        }
    }

    fn with(mut self, words: &'static str, address: &str) -> Self {
        self.action = Some((words, address.to_owned()));
        self
    }
}

const ANSWER: Duration = Duration::from_secs(15);
/// The first time a certificate is fetched as well.
const SERVE: Duration = Duration::from_secs(90);
const STOP: Duration = Duration::from_secs(30);
/// More than it ever prints.
const MOST: usize = 1 << 20;
const DNS_PAGE: &str = "https://login.tailscale.com/admin/dns";
const ADMIN: &str = "https://login.tailscale.com/";

/// "this Mac", "your Mac" and where its own window is, by system.
const fn words() -> (&'static str, &'static str, &'static str, &'static str) {
    if cfg!(target_os = "macos") {
        ("this Mac", "your Mac", "the menu bar", "mac")
    } else if cfg!(windows) {
        ("this PC", "your PC", "the system tray", "windows")
    } else {
        ("this computer", "your computer", "the system tray", "linux")
    }
}

/// What is kept of it, in a file of its own.
#[derive(Clone, Debug, Default, PartialEq)]
struct Kept {
    on: bool,
    /// Whose Tailscale it is: the one account whose devices are let in.
    login: String,
    /// The name this computer has there.
    name: String,
    /// The port that was published.
    port: Option<u16>,
}

pub struct Remote {
    file: PathBuf,
    program: Option<PathBuf>,
    kept: Mutex<Kept>,
    standing: Mutex<Standing>,
    /// One run at a time.
    busy: Mutex<()>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whose a request is that came to this computer's own address.
#[derive(Debug, PartialEq)]
pub enum Entry {
    /// Nobody sent it on.
    Own,
    /// A device of the person's own, by its address.
    Theirs(IpAddr),
    Refused(&'static str),
}

/// How a run ended.
enum Ran {
    NotThere,
    TimedOut,
    /// It asks for something only a person can do, on this page.
    Asks(String),
    Done {
        is_ok: bool,
        out: String,
        all: String,
    },
}

/// The places it is looked for (TailscaleCli.hpp `exe_candidates`): an app
/// has a PATH without most of them.
fn places() -> Vec<PathBuf> {
    if cfg!(target_os = "macos") {
        vec![
            "/Applications/Tailscale.app/Contents/MacOS/Tailscale".into(),
            "/usr/local/bin/tailscale".into(),
            "/opt/homebrew/bin/tailscale".into(),
        ]
    } else if cfg!(windows) {
        let programs = std::env::var_os("ProgramFiles");
        let programs = programs.map_or_else(|| PathBuf::from(r"C:\Program Files"), PathBuf::from);
        vec![programs.join("Tailscale").join("tailscale.exe")]
    } else {
        ["/usr/bin", "/usr/local/bin", "/usr/sbin", "/snap/bin"]
            .iter()
            .map(|folder| Path::new(folder).join("tailscale"))
            .collect()
    }
}

/// What it asks for when Serve was never turned on for the network: it
/// prints a page of its own and waits (`detect_serve_needs_enabling`).
fn asks(said: &str) -> Option<String> {
    let low = said.to_ascii_lowercase();
    let page = low.find(ADMIN).map(|at| {
        let page = said[at..].split_whitespace().next().unwrap_or_default();
        page.to_owned()
    });
    let is_off = low.contains("is not enabled on your tailnet")
        || low.contains("https certificates are not enabled");
    page.or_else(|| is_off.then(|| DNS_PAGE.to_owned()))
}

fn drain(mut from: impl Read + Send + 'static, is_out: bool, to: Sender<(bool, Vec<u8>)>) {
    std::thread::spawn(move || {
        let mut piece = [0; 4096];
        while let Ok(read @ 1..) = from.read(&mut piece) {
            if to.send((is_out, piece[..read].to_vec())).is_err() {
                return;
            }
        }
    });
}

fn end(mut child: Child) {
    let _ = child.kill();
    let _ = child.wait();
}

/// Runs it, for `most` at the longest; no shell has a part in it.
fn run(program: &Path, args: &[&str], most: Duration) -> Ran {
    if test_mode::refuse("Tailscale") {
        return Ran::NotThere;
    }
    let mut command = Command::new(program);
    command.args(args);
    command.stdin(Stdio::null());
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    // The app's own program is a command only when told so; else it opens
    // its window (`cli_environment`).
    #[cfg(target_os = "macos")]
    command.env("TAILSCALE_BE_CLI", "1");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let Ok(mut child) = command.spawn() else {
        return Ran::NotThere;
    };
    let (to, from) = channel();
    if let Some(out) = child.stdout.take() {
        drain(out, true, to.clone());
    }
    if let Some(errors) = child.stderr.take() {
        drain(errors, false, to);
    }
    let until = Instant::now() + most;
    // What it warns of is no part of an answer in JSON.
    let (mut out, mut all) = (Vec::new(), Vec::new());
    loop {
        let left = until.saturating_duration_since(Instant::now());
        match from.recv_timeout(left) {
            Ok((is_out, piece)) => {
                if all.len() + piece.len() > MOST {
                    end(child);
                    return Ran::TimedOut;
                }
                all.extend_from_slice(&piece);
                if is_out {
                    out.extend_from_slice(&piece);
                }
                if args[0] == "serve"
                    && let Some(page) = asks(&String::from_utf8_lossy(&all))
                {
                    end(child);
                    return Ran::Asks(page);
                }
            }
            Err(RecvTimeoutError::Timeout) => {
                end(child);
                return Ran::TimedOut;
            }
            // It closed both: it ends, or did.
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).trim().to_owned();
                return Ran::Done {
                    is_ok: status.success(),
                    out: text(&out),
                    all: text(&all),
                };
            }
            Ok(None) if Instant::now() < until => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                end(child);
                return Ran::TimedOut;
            }
        }
    }
}

/// What `tailscale serve status --json` says of the address phones use, the
/// usual port of https.
#[derive(Debug, Default, PartialEq)]
struct Served {
    /// The port on this computer that is published there, and nothing else.
    port: Option<u16>,
    is_other: bool,
    is_funnel: bool,
}

fn served(status: &Value) -> Served {
    let at_443 = |map: &Value| -> Vec<Value> {
        let map = map.as_object().into_iter().flatten();
        map.filter(|(at, _)| *at == "443" || at.ends_with(":443"))
            .map(|(_, value)| value.clone())
            .collect()
    };
    let mut found = Served::default();
    // What a command left running serves is told apart from the rest.
    let running = status["Foreground"].as_object().into_iter().flatten();
    for config in running.map(|(_, config)| config).chain([status]) {
        found.is_funnel |= at_443(&config["AllowFunnel"]).iter().any(|on| on == true);
        found.is_other |= (at_443(&config["TCP"]).iter())
            .any(|tcp| tcp["TCPForward"].as_str().is_some_and(|to| !to.is_empty()));
        for site in at_443(&config["Web"]) {
            for (path, handler) in site["Handlers"].as_object().into_iter().flatten() {
                let to = handler["Proxy"].as_str().unwrap_or_default();
                let port = (to.strip_prefix("http://127.0.0.1:"))
                    .or_else(|| to.strip_prefix("http://localhost:"))
                    .and_then(|port| port.trim_end_matches('/').parse().ok());
                match port.filter(|_| path == "/" && found.port.is_none()) {
                    Some(port) => found.port = Some(port),
                    None => found.is_other = true,
                }
            }
        }
    }
    found
}

/// Who and what this computer is in the person's network.
#[derive(Debug, PartialEq)]
struct Itself {
    login: String,
    name: String,
}

impl Remote {
    /// As it was left in `folder`. `program`: Tailscale's, where it is not
    /// in its usual place.
    pub fn open(folder: &Path, program: Option<PathBuf>) -> Self {
        let file = folder.join("remote.json");
        // One that cannot be read is off: that shuts nobody out for good.
        let read = std::fs::read(&file).ok();
        let read: Value =
            (read.and_then(|bytes| serde_json::from_slice(&bytes).ok())).unwrap_or_default();
        let text = |key: &str| read[key].as_str().unwrap_or_default().to_owned();
        let mut kept = Kept {
            on: read["on"] == true,
            login: text("login"),
            name: text("name"),
            port: read["port"].as_u64().and_then(|port| port.try_into().ok()),
        };
        kept.on &= !kept.login.is_empty() && is_name(&kept.name);
        let state = if kept.on { State::Looking } else { State::Off };
        Self {
            file,
            program,
            kept: Mutex::new(kept),
            standing: Mutex::new(Standing::new(state, "")),
            busy: Mutex::default(),
        }
    }

    fn keep(&self, change: impl FnOnce(&mut Kept)) -> Result<(), String> {
        let mut kept = lock(&self.kept);
        let mut next = kept.clone();
        change(&mut next);
        if next != *kept {
            let said = |error: std::io::Error| format!("{}: {error}", self.file.display());
            if let Some(folder) = self.file.parent() {
                std::fs::create_dir_all(folder).map_err(said)?;
            }
            let bytes =
                json!({ "on": next.on, "login": next.login, "name": next.name, "port": next.port });
            write_whole(&self.file, bytes.to_string().as_bytes(), true).map_err(said)?;
            *kept = next;
        }
        Ok(())
    }

    pub fn is_on(&self) -> bool {
        lock(&self.kept).on
    }

    pub fn standing(&self) -> Standing {
        lock(&self.standing).clone()
    }

    /// It is about to be asked.
    pub fn looks(&self) {
        lock(&self.standing).state = State::Looking;
    }

    pub fn failed(&self, why: String) {
        self.stands(Standing::new(State::Error, why));
    }

    fn stands(&self, standing: Standing) -> Standing {
        lock(&self.standing).clone_from(&standing);
        standing
    }

    /// The link for a phone that is somewhere else; empty while it is off.
    pub fn link(&self, token: &str) -> String {
        let kept = lock(&self.kept);
        match kept.on {
            true => format!("https://{}/r/{token}/", kept.name),
            false => String::new(),
        }
    }

    fn run(&self, args: &[&str], most: Duration) -> Ran {
        let program = match &self.program {
            Some(program) => Some(program.clone()),
            // A test never finds the person's own.
            None if edge_devices::MOCKED => None,
            None => places().into_iter().find(|place| place.is_file()),
        };
        program.map_or(Ran::NotThere, |program| run(&program, args, most))
    }

    /// Who this computer is there, or what is missing.
    fn itself(&self) -> Result<Itself, Standing> {
        let (this, your, place, page) = words();
        let missing = || {
            Standing::new(
                State::NotInstalled,
                format!(
                    "Remote access uses Tailscale, a free private network between {your} and your phone. Install it on both and sign in with the same account."
                ),
            )
            .with("Install Tailscale", &format!("https://tailscale.com/download/{page}"))
        };
        let (out, all) = match self.run(&["status", "--json"], ANSWER) {
            Ran::NotThere => return Err(missing()),
            Ran::TimedOut | Ran::Asks(_) => return Err(no_answer()),
            Ran::Done { out, all, .. } => (out, all),
        };
        let Ok(said) = serde_json::from_str::<Value>(&out) else {
            let why: String = all.chars().take(200).collect();
            return Err(match why.is_empty() {
                true => Standing::new(
                    State::Error,
                    "Tailscale gave an answer that could not be read.",
                ),
                false => Standing::new(State::Error, format!("Tailscale: {why}")),
            });
        };
        match said["BackendState"].as_str().unwrap_or_default() {
            "Running" => {}
            "NeedsLogin" | "Starting" | "NeedsMachineAuth" => {
                return Err(Standing::new(
                    State::NotSignedIn,
                    format!(
                        "Tailscale is installed but not signed in on {this}. Open Tailscale from {place} (or run `tailscale login`) and sign in with the same account as your phone, then try again."
                    ),
                ));
            }
            _ => {
                return Err(Standing::new(
                    State::NotRunning,
                    format!("Tailscale is not running on {this}. Start it, then try again."),
                ));
            }
        }
        let own = &said["Self"];
        let name = (own["DNSName"].as_str().unwrap_or_default())
            .trim_end_matches('.')
            .to_ascii_lowercase();
        let user = own["UserID"].to_string();
        let login = said["User"][user.as_str()]["LoginName"].as_str();
        let login = login.unwrap_or_default().to_lowercase();
        let certified = said["CertDomains"].as_array();
        if certified.is_none_or(Vec::is_empty) {
            return Err(Standing::new(
                State::HttpsOff,
                "HTTPS certificates are not enabled for your tailnet: Tailscale admin console > DNS > HTTPS Certificates > Enable, then try again.",
            )
            .with("Open DNS settings", DNS_PAGE));
        }
        // A computer that belongs to a tag has nobody's account.
        if login.is_empty() || login == "tagged-devices" || !is_name(&name) {
            return Err(Standing::new(
                State::Error,
                "Tailscale does not say whose computer this is, so the hub cannot tell your phone from others. Sign in to Tailscale here with your own account, then try again.",
            ));
        }
        Ok(Itself { login, name })
    }

    fn served(&self) -> Result<Served, Standing> {
        match self.run(&["serve", "status", "--json"], ANSWER) {
            Ran::Done {
                is_ok: true, out, ..
            } if out.is_empty() => Ok(Served::default()),
            Ran::Done {
                is_ok: true, out, ..
            } => serde_json::from_str(&out)
                .map(|said| served(&said))
                .map_err(|_| {
                    let why = "Tailscale gave an answer that could not be read.";
                    Standing::new(State::Error, why)
                }),
            Ran::Asks(page) => Err(asked(&page)),
            Ran::Done { all, .. } => Err(failed(&all)),
            _ => Err(no_answer()),
        }
    }

    /// Whether this address may be the hub's: what else is served there is
    /// the person's, and stays.
    fn may(&self, found: &Served, port: u16) -> Result<(), Standing> {
        if found.is_funnel {
            return Err(Standing::new(
                State::Open,
                "Tailscale Funnel is on for this computer's address, which opens it to the whole internet. The hub is not published there. Turn Funnel off (`tailscale funnel reset`), then try again.",
            ));
        }
        let before = lock(&self.kept).port;
        let is_ours = |at: u16| at == port || Some(at) == before;
        if found.is_other || found.port.is_some_and(|at| !is_ours(at)) {
            return Err(Standing::new(
                State::Taken,
                "Tailscale already serves something else at this computer's address, so the hub is not published there. Stop it (`tailscale serve status` shows it), then try again.",
            ));
        }
        Ok(())
    }

    /// `login`: whose computer it was when it was turned on.
    fn publish(&self, port: u16, login: Option<&str>) -> Result<Itself, Standing> {
        let itself = self.itself()?;
        // Another account's devices are not those that were let in.
        if login.is_some_and(|login| login != itself.login) {
            self.withdraw();
            return Err(Standing::new(
                State::Error,
                "Tailscale is signed in with another account now. Turn remote access off and on again to use that one.",
            ));
        }
        let found = self.served()?;
        self.may(&found, port)?;
        if found.port != Some(port) {
            let to = format!("http://127.0.0.1:{port}");
            match self.run(&["serve", "--bg", "--https=443", &to], SERVE) {
                Ran::Done { is_ok: true, .. } => {}
                Ran::Done { all, .. } => return Err(failed(&all)),
                Ran::Asks(page) => return Err(asked(&page)),
                _ => {
                    return Err(Standing::new(
                        State::NoAnswer,
                        "Tailscale did not finish within 90 seconds. Make sure it is running, then try again.",
                    ));
                }
            }
            let now = self.served()?;
            if now.port != Some(port) || now.is_other || now.is_funnel {
                self.may(&now, port)?;
                return Err(failed(""));
            }
        }
        Ok(itself)
    }

    /// Takes the hub's address away again, and nothing that is not its own.
    /// Whether nothing of it is left there.
    fn withdraw(&self) -> bool {
        let port = lock(&self.kept).port;
        if port.is_none() {
            return true;
        }
        match self.served() {
            Ok(found) if found.port == port && !found.is_other => {
                let ran = self.run(&["serve", "--https=443", "off"], STOP);
                matches!(ran, Ran::Done { is_ok: true, .. })
            }
            Ok(_) => true,
            Err(_) => false,
        }
    }

    /// Turns it on, for a hub at `port`, or off. How it stands then; what is
    /// missing leaves it as it was.
    pub fn turn(&self, on: bool, port: Option<u16>) -> Result<Standing, String> {
        if test_mode::refuse("remote access") {
            return Err(test_mode::refusal("remote access"));
        }
        let _one = lock(&self.busy);
        if !on {
            // Nobody is let in from here on, whatever Tailscale answers.
            self.keep(|kept| kept.on = false)?;
            // Of what could not be taken away it stays known that it is ours.
            let port = lock(&self.kept).port;
            let port = port.filter(|_| !self.withdraw());
            self.keep(|kept| {
                *kept = Kept {
                    port,
                    ..Kept::default()
                }
            })?;
            return Ok(self.stands(Standing::default()));
        }
        let port = port.ok_or("Turn the Mobile Hub on first.")?;
        Ok(match self.publish(port, None) {
            Ok(Itself { login, name }) => {
                self.keep(|kept| {
                    *kept = Kept {
                        on: true,
                        login,
                        name,
                        port: Some(port),
                    };
                })?;
                self.stands(serving())
            }
            Err(missing) => self.stands(missing),
        })
    }

    /// Makes it so again for a hub that opened, at `port`, or closed. Of
    /// one that is off nothing is run.
    pub fn settle(&self, port: impl FnOnce() -> Option<u16>) {
        let _one = lock(&self.busy);
        if !self.is_on() {
            return;
        }
        if test_mode::refuse("remote access") {
            return self.failed(test_mode::refusal("remote access"));
        }
        let Some(port) = port() else {
            self.withdraw();
            let waits = "Nothing is published while phones may not connect.";
            self.stands(Standing::new(State::Off, waits));
            return;
        };
        let login = lock(&self.kept).login.clone();
        self.stands(match self.publish(port, Some(&login)) {
            Ok(itself) => {
                match self.keep(|kept| (kept.name, kept.port) = (itself.name, Some(port))) {
                    Ok(()) => serving(),
                    Err(error) => Standing::new(State::Error, error),
                }
            }
            Err(missing) => missing,
        });
    }

    /// Whose a request is (`classify_serve_request`). One from elsewhere in
    /// the network may carry such headers too; they say nothing there.
    pub fn enter(&self, request: &Request) -> Entry {
        const MARKS: [&str; 7] = [
            "x-forwarded-for",
            "x-forwarded-host",
            "x-forwarded-proto",
            "forwarded",
            "via",
            "tailscale-user-login",
            "tailscale-funnel-request",
        ];
        let has = |name: &str| request.header(name).is_some();
        if !request.from.ip().to_canonical().is_loopback() || !MARKS.iter().any(|name| has(name)) {
            return Entry::Own;
        }
        let kept = lock(&self.kept);
        if !kept.on {
            return Entry::Refused("remote access is off");
        }
        // Nobody's name comes with a request from the internet.
        if has("tailscale-funnel-request") {
            return Entry::Refused("not from the internet");
        }
        let login = request.header("tailscale-user-login").unwrap_or_default();
        if login.is_empty() || login.to_lowercase() != kept.login {
            return Entry::Refused("this Tailscale account is not allowed");
        }
        let from = request.header("x-forwarded-for").unwrap_or_default();
        let from = from.rsplit(',').next().unwrap_or_default().trim();
        match from.parse::<IpAddr>().map(|ip| ip.to_canonical()) {
            // Never taken for this computer's own.
            Ok(ip) if !ip.is_loopback() && !ip.is_unspecified() => Entry::Theirs(ip),
            _ => Entry::Refused("no address"),
        }
    }
}

/// A name that can stand in a link.
fn is_name(name: &str) -> bool {
    name.contains('.')
        && name.len() <= 253
        && (name.bytes()).all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.')
}

fn serving() -> Standing {
    Standing::new(
        State::Serving,
        "Remote access is on. Your phone can reach this hub from anywhere through your tailnet.",
    )
}

fn no_answer() -> Standing {
    Standing::new(
        State::NoAnswer,
        "Tailscale is installed but did not answer within 15 seconds. Make sure Tailscale is running, then try again.",
    )
}

fn asked(page: &str) -> Standing {
    Standing::new(
        State::HttpsOff,
        "Tailscale Serve is not turned on for your tailnet. Enable Serve and HTTPS certificates in the Tailscale admin console, then try again.",
    )
    .with("Open the admin console", page)
}

fn failed(said: &str) -> Standing {
    let said: String = said.chars().take(300).collect();
    Standing::new(
        State::Error,
        match said.is_empty() {
            true => "Tailscale did not publish the hub.".to_owned(),
            false => format!("Tailscale did not publish the hub: {said}"),
        },
    )
}

#[cfg(test)]
#[path = "remote_tests.rs"]
pub(crate) mod tests;
