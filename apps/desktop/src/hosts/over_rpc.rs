//! A Moonraker's HTTP calls over another way to the printer: one that takes
//! JSON-RPC, as a U1 does through its account's broker
//! (`crate::snapmaker::broker`).
//!
//! Moonraker offers the same calls both ways, `GET printer/objects/list` as
//! `printer.objects.list`, a call's query as its `params`. So what reads and
//! commands a Klipper printer (`device::klipper`) is written once, against
//! [`Http`], and an [`Http`] with a [`Way`] sends it there. Only the calls
//! named here are: anything else is refused, not guessed at.

use std::{sync::Arc, time::Duration};

use serde_json::{Map, Value, json};

use super::{Address, Answer, Http, Timeouts, rpc::Failure};
use crate::api::i18n::tr;
use crate::device::NOT_HERE;

/// A way to a printer other than its own address.
pub trait Way: Send + Sync {
    /// `method` with `params`, answered within `within`: its `result`.
    fn ask(&self, method: &str, params: &Value, within: Duration) -> Result<Value, Failure>;
    /// The printer's serial.
    fn serial(&self) -> &str;
}

/// The calls that go over it: the method, the path, the RPC method.
const CALLS: [(&str, &str, &str); 10] = [
    ("GET", "machine/system_info", "machine.system_info"),
    ("GET", "printer/info", "printer.info"),
    ("GET", "printer/objects/list", "printer.objects.list"),
    ("GET", "printer/objects/query", "printer.objects.query"),
    ("GET", "server/files/metadata", "server.files.metadata"),
    ("POST", "printer/gcode/script", "printer.gcode.script"),
    ("POST", "printer/print/pause", "printer.print.pause"),
    ("POST", "printer/print/resume", "printer.print.resume"),
    ("POST", "printer/print/cancel", "printer.print.cancel"),
    ("POST", "printer/print/start", "printer.print.start"),
];

/// The RPC method and its parameters for a call; none where it is not one
/// of those.
fn translated(method: &str, path: &str) -> Option<(&'static str, Value)> {
    let (path, query) = path.split_once('?').unwrap_or((path, ""));
    let (.., rpc) = (CALLS.iter()).find(|(m, p, _)| *m == method && *p == path)?;
    let mut params = Map::new();
    for part in query.split('&').filter(|part| !part.is_empty()) {
        // `a&b=c`: an object without a list wants all of its fields.
        let (key, value) = match url::form_urlencoded::parse(part.as_bytes()).next() {
            Some((key, value)) => (key.into_owned(), value.into_owned()),
            None => continue,
        };
        let value = match (*rpc, part.contains('=')) {
            ("printer.objects.query", false) => Value::Null,
            ("printer.objects.query", true) => json!(value.split(',').collect::<Vec<_>>()),
            _ => json!(value),
        };
        params.insert(key, value);
    }
    Some((
        rpc,
        match *rpc {
            "printer.objects.query" => json!({ "objects": params }),
            _ => Value::Object(params),
        },
    ))
}

impl Http {
    /// The printer reached by `way` and by no address.
    pub fn over(way: Arc<dyn Way>, timeouts: Timeouts) -> Self {
        Self {
            address: Address {
                // No address: only what tells one printer from another
                // (the cameras running go by it).
                base: format!("snapmaker:{}/", way.serial()),
                host: String::new(),
                port: None,
                https: false,
                basic: None,
            },
            api_key: None,
            tls: ureq::tls::TlsConfig::builder().build(),
            timeouts,
            way: Some(way),
        }
    }

    /// Whether the printer is reached by a way of its own: its serial.
    pub fn serial(&self) -> Option<&str> {
        self.way.as_deref().map(Way::serial)
    }

    /// Refused where the printer is reached by a way of its own: only
    /// [`CALLS`] go over it.
    pub(crate) fn by_address_only(&self) -> Result<(), String> {
        match self.way {
            Some(_) => Err(tr(NOT_HERE)),
            None => Ok(()),
        }
    }

    /// `path` over the way there is, answered as Moonraker answers it over
    /// HTTP.
    pub(super) fn by_way(
        way: &dyn Way,
        method: &str,
        path: &str,
        within: Duration,
    ) -> Result<Answer, String> {
        let Some((rpc, params)) = translated(method, path) else {
            return Err(tr(NOT_HERE));
        };
        match way.ask(rpc, &params, within) {
            Ok(result) => Ok(Answer {
                status: 200,
                body: json!({ "result": result }).to_string(),
            }),
            Err(Failure::NoSuchMethod) => Err(tr(NOT_HERE)),
            Err(Failure::Error(said)) => Err(said),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_call_is_the_method_of_its_name() {
        assert_eq!(
            translated(
                "GET",
                "printer/objects/query?heater_bed&fan_generic%20cavity_fan&print_stats=state,filename"
            ),
            Some((
                "printer.objects.query",
                json!({ "objects": {
                    "heater_bed": null, "fan_generic cavity_fan": null, "print_stats": ["state", "filename"],
                } })
            ))
        );
        assert_eq!(
            translated("POST", "printer/gcode/script?script=G91%0AG1%20X10%2B1%3D"),
            Some((
                "printer.gcode.script",
                json!({ "script": "G91\nG1 X10+1=" })
            ))
        );
        assert_eq!(
            translated("POST", "printer/print/pause"),
            Some(("printer.print.pause", json!({})))
        );
        for (method, path) in [
            ("GET", "printer/print/pause"),
            ("GET", "server/webcams/list"),
            ("POST", "machine/reboot"),
        ] {
            assert_eq!(translated(method, path), None, "{method} {path}");
        }
    }
}
