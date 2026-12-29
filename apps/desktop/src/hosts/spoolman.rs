//! A Spoolman server: a spool inventory the person runs themselves
//! (Spoolman.cpp). Its list of spools, and the weight a print took off one.
//!
//! What the server sends is data and read as such: a field of another
//! kind is taken as missing, a spool without a number is left out, and an
//! answer that is no list of spools is refused. (The reference takes any
//! JSON for a list, so an error message of three fields is "Connected - 3
//! spools".)

use std::time::Duration;

use serde_json::{Value, json};

use super::{Connection, Http, Timeouts};
use crate::api::i18n::tr;

/// The most of an answer that is read. A spool is about a kilobyte.
const MOST: usize = 8 * 1024 * 1024;
/// The most letters shown of a name.
const LETTERS: usize = 200;

/// How long the server is waited for (Spoolman.cpp `timeout_connect`,
/// `timeout_max`).
pub fn timeouts() -> Timeouts {
    Timeouts {
        connect: Duration::from_secs(4),
        ask: Duration::from_secs(10),
        ..Timeouts::default()
    }
}

/// One spool, as far as it is shown.
#[derive(Clone, Debug, PartialEq)]
pub struct Spool {
    pub id: u64,
    pub vendor: String,
    pub name: String,
    pub material: String,
    /// `#rrggbb`, where the server gives one.
    pub color: Option<String>,
    pub location: String,
    /// Grams; none where the server does not know.
    pub remaining: Option<f64>,
}

/// Why something came to nothing.
#[derive(Clone, Debug, PartialEq)]
pub enum Trouble {
    /// The server could not be reached: nothing was asked of it.
    Unreached(String),
    /// It was asked and did not answer: it may have done it.
    Unanswered(String),
    /// It answered, and not what was asked for.
    Refused(String),
}

impl Trouble {
    pub fn said(&self) -> &str {
        match self {
            Self::Unreached(said) | Self::Unanswered(said) | Self::Refused(said) => said,
        }
    }
}

pub struct Spoolman {
    http: Http,
}

impl Spoolman {
    /// `address` as it was typed, with its user and password where it has
    /// them.
    pub fn new(address: &str, timeouts: Timeouts) -> Result<Self, String> {
        let connection = Connection {
            print_host: address.to_owned(),
            ..Connection::default()
        };
        Ok(Self {
            http: Http::new(&connection, timeouts)?,
        })
    }

    /// Every spool that is not archived.
    pub fn spools(&self) -> Result<Vec<Spool>, Trouble> {
        let body = self.asked("api/v1/spool", None)?;
        let list = match serde_json::from_slice(&body) {
            Ok(Value::Array(list)) => list,
            _ => {
                return Err(Trouble::Refused(tr(
                    "The answer is no list of spools. Is this the address of a Spoolman server?",
                )));
            }
        };
        Ok(list.iter().filter_map(spool).collect())
    }

    /// Takes `grams` off a spool.
    pub fn take(&self, id: u64, grams: f64) -> Result<(), Trouble> {
        self.asked(
            &format!("api/v1/spool/{id}/use"),
            Some(&json!({ "use_weight": grams })),
        )
        .map(drop)
    }

    fn asked(&self, path: &str, body: Option<&Value>) -> Result<Vec<u8>, Trouble> {
        match self.http.ask_raw(path, body, MOST) {
            Ok((status, body)) if (200..300).contains(&status) => Ok(body),
            Ok((status, _)) => Err(Trouble::Refused(format!("HTTP {status}"))),
            Err(error) => Err(trouble(&error)),
        }
    }
}

/// ureq's own text is not shown: it can hold the address.
fn trouble(error: &ureq::Error) -> Trouble {
    use std::io::ErrorKind as K;
    use ureq::{Error as E, Timeout as T};
    match error {
        E::Timeout(T::Resolve | T::Connect) | E::HostNotFound | E::ConnectionFailed => {
            Trouble::Unreached(tr("Spoolman could not be reached at its address."))
        }
        E::Io(io)
            if matches!(
                io.kind(),
                K::ConnectionRefused
                    | K::HostUnreachable
                    | K::NetworkUnreachable
                    | K::AddrNotAvailable
            ) =>
        {
            Trouble::Unreached(tr("Spoolman could not be reached at its address."))
        }
        E::Tls(_) | E::Pem(_) | E::Rustls(_) => {
            Trouble::Unreached(tr("Spoolman's HTTPS certificate is not trusted."))
        }
        E::BadUri(_) => Trouble::Unreached(tr(super::UNPARSABLE)),
        E::BodyExceedsLimit(_) => Trouble::Refused(tr("Spoolman's answer is too long.")),
        _ => Trouble::Unanswered(tr("Spoolman did not answer.")),
    }
}

fn spool(given: &Value) -> Option<Spool> {
    let filament = &given["filament"];
    let words = |value: &Value| -> String {
        (value.as_str().unwrap_or_default().trim().chars())
            .filter(|letter| !letter.is_control())
            .take(LETTERS)
            .collect()
    };
    if given["archived"] == true {
        return None;
    }
    Some(Spool {
        id: given["id"].as_u64().filter(|id| *id > 0)?,
        vendor: words(&filament["vendor"]["name"]),
        name: words(&filament["name"]),
        material: words(&filament["material"]),
        color: filament["color_hex"].as_str().and_then(color),
        location: words(&given["location"]),
        remaining: given["remaining_weight"]
            .as_f64()
            .filter(|grams| *grams >= 0.0),
    })
}

/// A colour of six digits, or eight with how opaque it is, which is left
/// off; anything else is none.
fn color(given: &str) -> Option<String> {
    let digits = given.trim().trim_start_matches('#');
    (matches!(digits.len(), 6 | 8) && digits.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| format!("#{}", digits[..6].to_ascii_lowercase()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hosts::mock::{Printer, Silent};

    /// The whole longer than the connecting, as in `timeouts`: Windows takes
    /// two seconds to say that a port is closed.
    fn quick() -> Timeouts {
        Timeouts {
            connect: Duration::from_millis(500),
            ask: Duration::from_millis(1200),
            ..Timeouts::default()
        }
    }

    /// What `spools` makes of an answer.
    fn answered(status: u16, body: &str) -> Result<Vec<Spool>, Trouble> {
        let body = body.to_owned();
        let server = Printer::start(Box::new(move |_, _| (status, body.clone())), None);
        let made = Spoolman::new(&server.address(), timeouts()).unwrap();
        let spools = made.spools();
        assert_eq!(server.asked(), ["GET /api/v1/spool"]);
        spools
    }

    #[test]
    fn spools_are_read_and_what_is_odd_in_them_is_left_out() {
        let spools = answered(
            200,
            r#"[
            {"id":3,"remaining_weight":712.4,"location":"Shelf","archived":false,"filament":
              {"name":"<b>Basic</b>","material":"PLA","color_hex":"FF8800","vendor":{"name":"Maker"}}},
            {"id":4,"archived":true,"filament":{"name":"Gone"}},
            {"id":5,"archived":null,"remaining_weight":"much","location":7,"filament":{"color_hex":"red;}","vendor":null}},
            {"id":6,"remaining_weight":-2,"filament":{"color_hex":"11223344","name":"a\nb"}},
            {"id":-1},{"id":"8"},"nine",null]"#,
        )
        .unwrap();
        assert_eq!(
            spools.iter().map(|spool| spool.id).collect::<Vec<_>>(),
            [3, 5, 6]
        );
        // Markup is words like any other: the page writes it as text.
        assert_eq!(spools[0].name, "<b>Basic</b>");
        assert_eq!(spools[0].color.as_deref(), Some("#ff8800"));
        assert_eq!(spools[0].remaining, Some(712.4));
        let (odd, name) = (&spools[1], &spools[2].name);
        assert_eq!((&odd.color, odd.remaining), (&None, None));
        assert_eq!((odd.location.as_str(), name.as_str()), ("", "ab"));
        assert_eq!(spools[2].color.as_deref(), Some("#112233"));
        assert_eq!(spools[2].remaining, None);
    }

    #[test]
    fn an_answer_that_is_no_list_of_spools_is_refused() {
        for body in ["", "<html>hello</html>", r#"{"detail":"no","a":1}"#, "[{"] {
            let trouble = answered(200, body).unwrap_err();
            assert!(trouble.said().contains("no list of spools"), "{trouble:?}");
        }
        assert_eq!(
            answered(500, "[]"),
            Err(Trouble::Refused("HTTP 500".into()))
        );
        let long = format!("[\"{}\"]", "x".repeat(MOST));
        assert_eq!(
            answered(200, &long),
            Err(Trouble::Refused("Spoolman's answer is too long.".into()))
        );
    }

    #[test]
    fn a_server_that_is_off_and_one_that_hangs_are_told_apart() {
        let off = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = off.local_addr().unwrap().to_string();
        drop(off);
        let trouble = Spoolman::new(&address, quick())
            .unwrap()
            .take(1, 2.0)
            .unwrap_err();
        assert!(matches!(trouble, Trouble::Unreached(_)), "{trouble:?}");

        let silent = Silent::start();
        let began = std::time::Instant::now();
        let hung = Spoolman::new(&format!("127.0.0.1:{}", silent.port), quick()).unwrap();
        let trouble = hung.take(1, 2.0).unwrap_err();
        assert!(matches!(trouble, Trouble::Unanswered(_)), "{trouble:?}");
        assert!(began.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn the_password_goes_in_a_header_and_a_redirect_is_not_followed() {
        let server = Printer::start(Box::new(|_, _| (200, "{}".into())), None);
        let address = format!("http://me:word@{}/spools/", server.address());
        let made = Spoolman::new(&address, timeouts()).unwrap();
        made.take(12, 3.5).unwrap();
        let got = &server.got()[0];
        assert_eq!(
            (got.method.as_str(), got.url.as_str()),
            ("PUT", "/spools/api/v1/spool/12/use")
        );
        assert_eq!(got.header("Authorization"), Some("Basic bWU6d29yZA=="));
        assert_eq!(got.body, br#"{"use_weight":3.5}"#);

        let away = Printer::start(Box::new(|_, _| (307, String::new())), None);
        let trouble = Spoolman::new(&away.address(), timeouts()).unwrap().spools();
        assert_eq!(trouble, Err(Trouble::Refused("HTTP 307".into())));
    }
}
