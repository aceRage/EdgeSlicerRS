//! One JSON-RPC question to a Moonraker over its websocket (`/websocket`,
//! on the port the printer is reached at), for the methods it answers there
//! and not over HTTP.
//!
//! The reference asks a U1 on the local network the same way: its Device
//! page's requests go to `ws://<printer>/websocket` as they are
//! (GUI/U1WsRoute.hpp), and "method not found" (-32601) says the printer
//! has no such method there (Utils/U1LocalFirst.cpp `is_method_not_found`).

use std::{
    net::{TcpStream, ToSocketAddrs},
    time::{Duration, Instant},
};

use serde_json::{Value, json};
use tungstenite::{Message, client::ClientRequestBuilder};

use super::{Http, TIMED_OUT, io_said};
use crate::api::i18n::tr;

/// Why a method gave no result.
#[derive(Clone, Debug, PartialEq)]
pub enum Failure {
    /// The printer has no such method.
    NoSuchMethod,
    Error(String),
}

const NO_SUCH_METHOD: i64 = -32601;

impl Failure {
    /// The `error` of an answer.
    pub fn of(error: &Value) -> Self {
        if error["code"] == NO_SUCH_METHOD {
            return Failure::NoSuchMethod;
        }
        Failure::Error(match error["message"].as_str() {
            Some(why) => format!("The printer refused: {why}"),
            None => "The printer refused.".into(),
        })
    }
}

fn said(error: &tungstenite::Error) -> Failure {
    Failure::Error(match error {
        tungstenite::Error::Io(io) => io_said(io),
        tungstenite::Error::Http(_) => {
            "The printer declined the connection to its websocket.".into()
        }
        _ => "The printer's websocket could not be read.".into(),
    })
}

impl Http {
    /// `method` with `params`, on a connection of its own: its `result`,
    /// the whole question within `within`. The key goes in the handshake's
    /// header, as with every other request.
    pub fn rpc(&self, method: &str, params: &Value, within: Duration) -> Result<Value, Failure> {
        if let Some(way) = &self.way {
            return way.ask(method, params, within);
        }
        if self.address.https {
            return Err(Failure::Error(
                "A printer at an https address cannot be asked over its websocket.".into(),
            ));
        }
        let until = Instant::now() + within;
        let io = |error: std::io::Error| Failure::Error(io_said(&error));
        crate::test_mode::reach(&self.address.host, "a printer's websocket").map_err(io)?;
        let at = (self.address.host.as_str(), self.address.port.unwrap_or(80))
            .to_socket_addrs()
            .map_err(io)?
            .next()
            .ok_or_else(|| Failure::Error(tr(super::UNPARSABLE)))?;
        let connect = self.timeouts.connect.min(within);
        let stream = TcpStream::connect_timeout(&at, connect).map_err(io)?;
        stream
            .set_read_timeout(Some(connect))
            .and_then(|()| stream.set_write_timeout(Some(connect)))
            .map_err(io)?;
        let url = format!(
            "{}websocket",
            self.address.base.replacen("http://", "ws://", 1)
        );
        let mut request = ClientRequestBuilder::new(
            url.parse()
                .map_err(|_| Failure::Error(tr(super::UNPARSABLE)))?,
        );
        if let Some(key) = &self.api_key {
            request = request.with_header("X-Api-Key", key.as_str());
        }
        if let Some(basic) = &self.address.basic {
            request = request.with_header("Authorization", basic.as_str());
        }
        let (mut socket, _) =
            tungstenite::client(request, stream).map_err(|error| match error {
                tungstenite::HandshakeError::Failure(error) => said(&error),
                tungstenite::HandshakeError::Interrupted(_) => Failure::Error(tr(TIMED_OUT)),
            })?;
        socket
            .get_ref()
            .set_read_timeout(Some(Duration::from_millis(200)))
            .map_err(io)?;
        let id = 1;
        let asked = json!({ "jsonrpc": "2.0", "method": method, "params": params, "id": id });
        socket
            .send(Message::text(asked.to_string()))
            .map_err(|error| said(&error))?;
        while Instant::now() < until {
            let text = match socket.read() {
                Ok(Message::Text(text)) => text,
                Ok(Message::Close(_)) => break,
                Ok(_) => continue,
                Err(tungstenite::Error::Io(error))
                    if matches!(
                        error.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) =>
                {
                    continue;
                }
                Err(error) => return Err(said(&error)),
            };
            // Moonraker tells every client its notifications too.
            let Ok(message) = serde_json::from_str::<Value>(text.as_str()) else {
                continue;
            };
            if message["id"] != id {
                continue;
            }
            let _ = socket.close(None);
            if let Some(error) = message.get("error").filter(|error| !error.is_null()) {
                return Err(Failure::of(error));
            }
            return Ok(message["result"].clone());
        }
        Err(Failure::Error(tr(TIMED_OUT)))
    }
}
