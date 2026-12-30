//! The Snapmaker account: the addresses of its two regions, the sign-in
//! window's guard, and reading what the service answers.
//!
//! The reference opens `https://id.snapmaker.com?from=orca` (`.cn` for
//! China) and takes the token from the address the page then goes to,
//! `<redirect>?token=<T>&_act=login_success`
//! (WebSMUserLoginDialog.cpp l.66-80 and `OnNavigationRequest`).
//!
//! **Differs**: the reference takes a `token=` from any address, wherever
//! the window has got to. Here the window shows the sign-in host and the
//! sites its own buttons sign in through ([`PROVIDERS`]), and a token is
//! never read from an address of theirs.

use serde_json::{Value, json};
use url::Url;

/// The window's label: the app's commands refuse every window but `main`.
pub const WINDOW: &str = "snapmaker-sign-in";

/// For tests and for looking at the page: a stand-in for the account's
/// side, on this computer only.
pub const OVERRIDE: &str = "EDGE_SNAPMAKER_ACCOUNT";

/// Where the account is: Snapmaker keeps China's apart
/// (`get_country_code()` "CN" in the reference).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Region {
    #[default]
    Global,
    China,
}

impl Region {
    pub fn id(self) -> &'static str {
        match self {
            Region::Global => "global",
            Region::China => "china",
        }
    }

    pub fn of(id: &str) -> Option<Region> {
        [Region::Global, Region::China]
            .into_iter()
            .find(|region| region.id() == id)
    }
}

/// The addresses of a region.
#[derive(Clone, Debug, PartialEq)]
pub struct Sites {
    /// The sign-in page.
    pub page: Url,
    /// Who a token belongs to (`m_userInfoUrl`).
    pub lookup: String,
    /// Ends a token (GUI_App.cpp `sm_request_user_logout`).
    pub revoke: String,
    /// What `/user/device/...` is under.
    pub api: String,
}

impl Sites {
    pub fn of(region: Region) -> Sites {
        // China's sign-in page is on one host and its service on another.
        let (id, api) = match region {
            Region::Global => ("https://id.snapmaker.com", "https://id.snapmaker.com/api"),
            Region::China => ("https://id.snapmaker.cn", "https://api.snapmaker.cn/api"),
        };
        Sites::at(id, api).expect("a URL")
    }

    fn at(id: &str, api: &str) -> Option<Sites> {
        Some(Sites {
            page: Url::parse(&format!("{id}/?from=orca")).ok()?,
            lookup: format!("{api}/common/accounts/current"),
            revoke: format!("{api}/oauth2/revoke"),
            api: api.to_owned(),
        })
    }

    /// The region's, or the stand-in `value` names: `http://127.0.0.1:<port>`
    /// and nothing else (refused otherwise, never the real one instead).
    pub fn or_stand_in(region: Region, value: Option<&str>) -> Result<Sites, String> {
        let Some(value) = value.filter(|value| !value.is_empty()) else {
            return Ok(Sites::of(region));
        };
        let base = value.trim_end_matches('/');
        Url::parse(base)
            .ok()
            .filter(|url| {
                url.scheme() == "http"
                    && url.host_str() == Some("127.0.0.1")
                    && url.username().is_empty()
                    && url.password().is_none()
                    && url.path() == "/"
                    && url.query().is_none()
            })
            .and_then(|_| Sites::at(base, &format!("{base}/api")))
            .ok_or_else(|| {
                format!("{OVERRIDE} must be http://127.0.0.1:<port>; nothing was asked.")
            })
    }
}

/// What the sign-in window does with a navigation.
#[derive(PartialEq)]
pub enum Navigation {
    /// The sign-in host's own pages, and those of [`PROVIDERS`].
    Allow,
    /// The token handed over: stopped, so that no page is loaded with it in
    /// its address.
    Token(String),
    /// Anywhere else, by its host: stopped, and not opened elsewhere.
    Refuse(String),
}

impl std::fmt::Debug for Navigation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Never the token.
        match self {
            Navigation::Allow => f.write_str("Allow"),
            Navigation::Token(_) => f.write_str("Token(..)"),
            Navigation::Refuse(host) => write!(f, "Refuse({host})"),
        }
    }
}

/// Whom the sign-in page's buttons (GitHub, Google, Facebook, Apple) sign in
/// through, each with the hosts under it: its page goes to
/// `https://api.snapmaker.com/api/oauth2/third/<name>`, that to one of
/// these, and that back to `https://id.snapmaker.com/api/oauth2/callback/<name>`.
/// `youtube.com`: Google's own sign-in passes through it. `fbsbx.com`:
/// Facebook's check that somebody is there; `challenges.cloudflare.com`:
/// the same of the sign-in host.
const PROVIDERS: [&str; 7] = [
    "google.com",
    "youtube.com",
    "apple.com",
    "facebook.com",
    "fbsbx.com",
    "github.com",
    "challenges.cloudflare.com",
];

fn provider(url: &Url) -> bool {
    let Some(host) = secure_host(url) else {
        return false;
    };
    let known = PROVIDERS.iter().any(|site| {
        (host.strip_suffix(site)).is_some_and(|before| before.is_empty() || before.ends_with('.'))
    });
    // Google passes through the person's own country's as well
    // (accounts.google.de, .co.uk, .com.au).
    let country = host.strip_prefix("accounts.google.").is_some_and(|end| {
        let end = (end.strip_prefix("co.").or(end.strip_prefix("com."))).unwrap_or(end);
        end.len() == 2 && end.bytes().all(|b| b.is_ascii_lowercase())
    });
    known || country
}

/// The host of a plain `https` address: no port, no name in it.
fn secure_host(url: &Url) -> Option<&str> {
    let plain = url.scheme() == "https"
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none();
    url.host_str().filter(|_| plain)
}

/// The guard. The window begins on the sign-in page and this lets it show
/// that host and those it signs in through, no other.
pub fn navigation(url: &Url, page: &Url) -> Navigation {
    // What these have in their addresses is their own, whatever its name.
    if provider(url) {
        return Navigation::Allow;
    }
    let refuse = || Navigation::Refuse(url.host_str().unwrap_or_default().to_owned());
    // Its buttons begin at the service's own host (`api.` beside `id.`).
    let service = (page.host_str())
        .and_then(|host| host.strip_prefix("id."))
        .zip(secure_host(url).and_then(|host| host.strip_prefix("api.")))
        .is_some_and(|(page, url)| page == url);
    let own = service || url.origin() == page.origin();
    // `form_urlencoded` reads a bare "+" as a space; a token may hold one.
    let query = url.query().unwrap_or_default().replace('+', "%2B");
    let mut token = None;
    let mut act = None;
    for (key, value) in url::form_urlencoded::parse(query.as_bytes()) {
        match &*key {
            "token" if token.is_none() => token = Some(value.into_owned()),
            "_act" if act.is_none() => act = Some(value.into_owned()),
            _ => {}
        }
    }
    if let Some(token) = token {
        let handed = match act.as_deref() {
            Some(act) => act == "login_success",
            // A page of the host's own may have a `token` of another kind
            // in its address (a link from a mail).
            None => !own,
        };
        if handed {
            return if token_ok(&token) {
                Navigation::Token(token)
            } else {
                refuse()
            };
        }
    }
    let empty = url.scheme() == "about" && matches!(url.path(), "blank" | "srcdoc");
    if empty || (own && url.username().is_empty() && url.password().is_none()) {
        Navigation::Allow
    } else {
        refuse()
    }
}

/// A token goes into a header: letters, digits and `-._~+/=`, at most 8 KiB.
pub fn token_ok(text: &str) -> bool {
    crate::ultranet::account::credential_ok(text)
}

/// Who is signed in.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct User {
    pub id: String,
    pub name: String,
}

/// A printer of the account, as `/user/device/list` lists it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CloudPrinter {
    /// The account's own id of it.
    pub id: String,
    pub sn: String,
    pub name: String,
    pub online: bool,
    /// Its address on its own network, where the list has it.
    pub ip: String,
}

fn text(value: &Value) -> String {
    match value {
        Value::String(text) => text.trim().to_owned(),
        Value::Number(number) => number.to_string(),
        _ => String::new(),
    }
}

impl User {
    /// The `data` of the account lookup (SnapmakerSilentLogin.cpp
    /// `read_account_answer`): none without an id. The name is the
    /// nickname, else the account's.
    pub fn read(data: &Value) -> Option<User> {
        let id = text(&data["id"]);
        let name = [&data["nickname"], &data["account"]]
            .into_iter()
            .map(text)
            .find(|name| !name.is_empty())
            .unwrap_or_default();
        (!id.is_empty()).then_some(User { id, name })
    }

    pub fn json(&self) -> Value {
        json!({ "id": self.id, "nickname": self.name })
    }
}

impl CloudPrinter {
    /// One entry of the list. Without an id or a serial it can be neither
    /// told from another nor asked anything, and is left out, as the
    /// bundled page does.
    pub fn read(entry: &Value) -> Option<CloudPrinter> {
        let printer = CloudPrinter {
            id: text(&entry["deviceId"]),
            sn: text(&entry["sn"]),
            name: text(&entry["name"]),
            online: entry["online"].as_bool().unwrap_or(false)
                || entry["online"].as_i64().is_some_and(|online| online != 0),
            ip: text(&entry["ip"]),
        };
        // The serial is the first part of the printer's MQTT topics.
        let plain = |c: char| c.is_ascii_alphanumeric() || "-_.".contains(c);
        (!printer.id.is_empty() && !printer.sn.is_empty() && printer.sn.chars().all(plain))
            .then_some(printer)
    }

    /// Its name, or its serial where it has none.
    pub fn shown(&self) -> &str {
        if self.name.is_empty() {
            &self.sn
        } else {
            &self.name
        }
    }

    pub fn json(&self) -> Value {
        json!({
            "deviceId": self.id, "sn": self.sn, "name": self.name,
            "online": self.online, "ip": self.ip,
        })
    }
}

#[cfg(test)]
#[path = "account_tests.rs"]
mod tests;
