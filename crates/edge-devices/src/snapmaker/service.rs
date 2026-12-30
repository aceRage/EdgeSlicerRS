//! What the account's service is asked, over HTTPS with the certificate
//! checked.
//!
//! - Whose token it is: `GET .../common/accounts/current`, the token bare in
//!   `Authorization` (GUI_App.cpp `sm_lookup_account`).
//! - Its end: `POST .../oauth2/revoke`, the form's `token`
//!   (`sm_request_user_logout`).
//! - The account's printers: `POST .../user/device/list`, `Bearer <token>`,
//!   as Snapmaker's bundled page asks (main.*.js).
//!
//! - The way to its printers: `GET .../user/device/getMqttCert`, the same
//!   way ([`super::broker`]), and before each connection
//!   `GET .../user/device/checkAuth?deviceId&certId&sn` for a printer.
//!
//! An answer is `{ code, msg, data }`: 200 or 0 is success, whatever the
//! HTTP status; 401, 100110 and 100000 to 199999 mean that the session is
//! over, as the bundled page reads them.
//!
//! The token is in a header or the body, never in an address; redirects are
//! not followed, which would carry it elsewhere; and it is taken out of
//! whatever the service says before that is shown.

use std::time::Duration;

use serde_json::{Value, json};

use super::account::{CloudPrinter, Sites, User};
use super::broker::Pass;
use crate::hosts::snapmaker::encode;

/// Why the service gave nothing.
#[derive(Clone, Debug, PartialEq)]
pub enum Trouble {
    /// It does not take the token (any more).
    Ended,
    /// It did not answer.
    Unreachable,
    /// The certificate for the broker is over (601005 `deviceCertInvalid`).
    Certificate,
    /// Anything else, in words to show.
    Said(String),
}

/// [`Trouble::Certificate`] in words.
pub const CERTIFICATE_OVER: &str =
    "Snapmaker's service no longer takes the account's certificate for its broker.";

#[derive(Clone, Copy, Debug)]
pub struct Timeouts {
    pub connect: Duration,
    /// A whole question (`sm_lookup_account`: 15 s).
    pub ask: Duration,
}

impl Default for Timeouts {
    fn default() -> Self {
        Self {
            connect: Duration::from_secs(8),
            ask: Duration::from_secs(15),
        }
    }
}

/// The largest answer read.
const LIMIT: u64 = 4 << 20;

#[derive(Clone, Debug)]
pub struct Service {
    pub sites: Sites,
    pub timeouts: Timeouts,
}

enum Ask<'a> {
    Get,
    Json(&'a Value),
    Form(&'a str, &'a str),
}

impl Service {
    fn ask(&self, url: &str, authorization: Option<&str>, ask: &Ask) -> Result<Value, Trouble> {
        let agent = crate::test_mode::agent(
            ureq::Agent::config_builder()
                .http_status_as_error(false)
                .max_redirects(0)
                .user_agent("EdgeSlicerRS")
                .timeout_connect(Some(self.timeouts.connect))
                .timeout_global(Some(self.timeouts.ask))
                .build(),
        );
        fn with<B>(
            request: ureq::RequestBuilder<B>,
            authorization: Option<&str>,
        ) -> ureq::RequestBuilder<B> {
            let request = request.header("Accept", "application/json");
            match authorization {
                Some(value) => request.header("Authorization", value),
                None => request,
            }
        }
        let sent = match ask {
            Ask::Get => with(agent.get(url), authorization).call(),
            Ask::Json(body) => with(agent.post(url), authorization)
                .header("Content-Type", "application/json")
                .send(body.to_string()),
            Ask::Form(key, value) => {
                with(agent.post(url), authorization).send_form([(*key, *value)])
            }
        };
        // ureq's own text is not shown: it can hold the address.
        let mut answer = sent.map_err(|error| match error {
            ureq::Error::Tls(_) | ureq::Error::Pem(_) | ureq::Error::Rustls(_) => {
                Trouble::Said("The certificate of Snapmaker's service is not trusted.".into())
            }
            _ => Trouble::Unreachable,
        })?;
        let status = answer.status().as_u16();
        let body = (answer.body_mut().with_config())
            .limit(LIMIT)
            .read_to_string()
            .map_err(|_| Trouble::Unreachable)?;
        read(status, &body)
    }

    /// Whose token it is.
    pub fn user(&self, token: &str) -> Result<User, Trouble> {
        let data = self
            .ask(&self.sites.lookup, Some(token), &Ask::Get)
            .map_err(|trouble| clean(trouble, token))?;
        // An answer without an account is a refusal (`read_account_answer`).
        User::read(&data).ok_or(Trouble::Ended)
    }

    /// Ends the token at the service.
    pub fn revoke(&self, token: &str) -> Result<(), Trouble> {
        self.ask(&self.sites.revoke, None, &Ask::Form("token", token))
            .map(|_| ())
            .map_err(|trouble| clean(trouble, token))
    }

    /// The account's printers.
    pub fn printers(&self, token: &str) -> Result<Vec<CloudPrinter>, Trouble> {
        // Every filter named and empty, as the bundled page asks.
        let all = json!({
            "name": null, "mac": null, "sn": null, "productName": null,
            "productCode": null, "pageIndex": null, "pageRows": null,
        });
        let url = format!("{}/user/device/list", self.sites.api);
        let data = self
            .ask(&url, Some(&format!("Bearer {token}")), &Ask::Json(&all))
            .map_err(|trouble| clean(trouble, token))?;
        let list = data.as_array().ok_or_else(|| {
            Trouble::Said("Snapmaker's service answered without a list of printers.".into())
        })?;
        Ok(list.iter().filter_map(CloudPrinter::read).collect())
    }
}

impl Service {
    /// One step of a file's way to the storage (`create`, `completed`,
    /// `cancel`; [`super::send`]).
    pub fn upload(&self, token: &str, what: &str, body: &Value) -> Result<Value, Trouble> {
        let url = format!("{}/user/device/upload/{what}", self.sites.api);
        self.ask(&url, Some(&format!("Bearer {token}")), &Ask::Json(body))
            .map_err(|trouble| clean(trouble, token))
    }

    /// What the account signs in to its broker with. In memory only: it
    /// holds a private key.
    pub fn broker(&self, token: &str) -> Result<Pass, Trouble> {
        let url = format!("{}/user/device/getMqttCert", self.sites.api);
        let data = self
            .ask(&url, Some(&format!("Bearer {token}")), &Ask::Get)
            .map_err(|trouble| clean(trouble, token))?;
        Pass::read(&data).ok_or_else(|| {
            Trouble::Said("Snapmaker's service answered without a way to its broker.".into())
        })
    }

    /// Has the broker opened to a printer for the certificate of `pass`,
    /// which goes by the client's id there. The page asks before each
    /// connection.
    pub fn allow(&self, token: &str, pass: &Pass, id: &str, sn: &str) -> Result<(), Trouble> {
        let url = format!(
            "{}/user/device/checkAuth?deviceId={}&certId={}&sn={}",
            self.sites.api,
            encode(id, false),
            encode(&pass.client_id, false),
            encode(sn, false),
        );
        self.ask(&url, Some(&format!("Bearer {token}")), &Ask::Get)
            .map(|_| ())
            .map_err(|trouble| clean(trouble, token))
    }
}

/// The token out of what the service said.
fn clean(trouble: Trouble, token: &str) -> Trouble {
    match trouble {
        Trouble::Said(said) => Trouble::Said(said.replace(token, "***")),
        other => other,
    }
}

/// The `data` of an answer.
fn read(status: u16, body: &str) -> Result<Value, Trouble> {
    let answer: Value = serde_json::from_str(body).unwrap_or_default();
    let code = (answer["code"].as_i64())
        .or_else(|| answer["code"].as_str().and_then(|code| code.parse().ok()));
    let over = |code: i64| code == 401 || (100_000..=199_999).contains(&code);
    match code {
        Some(code) if over(code) => Err(Trouble::Ended),
        Some(601_005) => Err(Trouble::Certificate),
        _ if status == 401 || status == 403 => Err(Trouble::Ended),
        Some(0 | 200) => Ok(answer["data"].clone()),
        None if (200..300).contains(&status) && answer.is_object() => Ok(answer["data"].clone()),
        code => {
            let code = code.unwrap_or(status.into());
            let why: String = (answer["msg"].as_str().unwrap_or_default().chars())
                .filter(|c| !c.is_control())
                .take(200)
                .collect();
            Err(Trouble::Said(if why.is_empty() {
                format!("Snapmaker's service refused ({code}).")
            } else {
                format!("Snapmaker's service refused ({code}): {why}")
            }))
        }
    }
}

#[cfg(test)]
#[path = "service_tests.rs"]
mod tests;
