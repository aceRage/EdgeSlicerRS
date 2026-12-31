//! The little of HTTP/1.1 the hub speaks: one request on a connection and
//! one answer, then it is closed, as the C++ hub does it (HttpServer.cpp,
//! RemoteHub.cpp `read_request`, `respond`). So a phone that is not asking
//! holds no thread and no memory here.
//!
//! Everything a request may bring is limited before it is read: its head,
//! its body, and the time it takes over them.

use std::{
    io::{ErrorKind, Read, Write},
    net::{IpAddr, SocketAddr, TcpStream},
    time::{Duration, Instant},
};

use serde_json::{Value, json};

/// A request's first line and headers (RemoteHub.cpp `MAX_HEAD`).
pub const MAX_HEAD: usize = 16 * 1024;
const MAX_HEADERS: usize = 64;
/// How long a request may take to arrive whole, and an answer to leave.
pub const HEAD_TIME: Duration = Duration::from_secs(10);
const SEND_TIME: Duration = Duration::from_secs(20);

/// A request read, without its body.
#[derive(Debug, Clone)]
pub struct Request {
    pub method: String,
    /// Before the `?`, as it was sent (still percent-encoded).
    pub path: String,
    pub query: String,
    /// When all of it has to have come.
    until: Instant,
    /// Names in lower case.
    headers: Vec<(String, String)>,
    /// What came after the head.
    rest: Vec<u8>,
    pub from: SocketAddr,
}

/// Why a request is not read further.
#[derive(Debug, PartialEq)]
pub enum Refusal {
    /// The connection ended or went quiet: nothing to answer.
    Gone,
    Bad,
    HeadTooLarge,
    BodyTooLarge,
    LengthRequired,
}

impl Request {
    /// The one header of that name (in lower case). Two of the same are
    /// refused when the head is read, where that matters.
    /// The same, of whoever sent it on to this computer.
    pub fn of(&self, from: IpAddr) -> Self {
        Self {
            from: SocketAddr::new(from, 0),
            ..self.clone()
        }
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        (self.headers.iter())
            .find(|(n, _)| n == name)
            .map(|(_, value)| value.as_str())
    }

    /// The value of `name` in the query, decoded.
    pub fn asked(&self, name: &str) -> Option<String> {
        field(&self.query, name)
    }

    pub fn is_json(&self) -> bool {
        let kind = self.header("content-type").unwrap_or_default();
        let kind = kind.split(';').next().unwrap_or_default().trim();
        kind.eq_ignore_ascii_case("application/json")
    }

    fn length(&self) -> Result<usize, Refusal> {
        if self.header("transfer-encoding").is_some() {
            return Err(Refusal::LengthRequired);
        }
        match self.header("content-length") {
            None => Ok(0),
            Some(text) if !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit()) => {
                text.parse().map_err(|_| Refusal::BodyTooLarge)
            }
            Some(_) => Err(Refusal::Bad),
        }
    }

    /// The body, in the time the head began, when it says it is no longer than `limit`.
    pub fn body(&mut self, stream: &mut TcpStream, limit: usize) -> Result<Vec<u8>, Refusal> {
        let length = self.length()?;
        if length > limit {
            return Err(Refusal::BodyTooLarge);
        }
        let mut body = std::mem::take(&mut self.rest);
        body.truncate(length);
        let until = self.until;
        let mut part = [0; 4096];
        while body.len() < length {
            let want = part.len().min(length - body.len());
            let n = read_by(stream, &mut part[..want], until)?;
            body.extend_from_slice(&part[..n]);
        }
        Ok(body)
    }
}

/// Reads some bytes, by `until` at the latest.
pub fn read_by(stream: &mut TcpStream, into: &mut [u8], until: Instant) -> Result<usize, Refusal> {
    loop {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() || stream.set_read_timeout(Some(left)).is_err() {
            return Err(Refusal::Gone);
        }
        match stream.read(into) {
            Ok(0) => return Err(Refusal::Gone),
            Ok(n) => return Ok(n),
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(_) => return Err(Refusal::Gone),
        }
    }
}

/// Reads a request's head from `stream`.
pub fn read(stream: &mut TcpStream) -> Result<Request, Refusal> {
    let from = stream.peer_addr().map_err(|_| Refusal::Gone)?;
    let until = Instant::now() + HEAD_TIME;
    let mut held = Vec::with_capacity(1024);
    let mut part = [0; 2048];
    let end = loop {
        let looked = held.len().saturating_sub(3);
        let n = read_by(stream, &mut part, until)?;
        held.extend_from_slice(&part[..n]);
        if let Some(at) = held[looked..].windows(4).position(|w| w == b"\r\n\r\n") {
            break looked + at;
        }
        if held.len() > MAX_HEAD {
            return Err(Refusal::HeadTooLarge);
        }
    };
    if end > MAX_HEAD {
        return Err(Refusal::HeadTooLarge);
    }
    let rest = held.split_off(end + 4);
    held.truncate(end);
    let mut request = parse(&held, rest, from).ok_or(Refusal::Bad)?;
    request.until = until;
    Ok(request)
}

fn parse(head: &[u8], rest: Vec<u8>, from: SocketAddr) -> Option<Request> {
    let head = std::str::from_utf8(head).ok()?;
    let mut lines = head.split("\r\n");
    let mut first = lines.next()?.split(' ');
    let (method, target, version) = (first.next()?, first.next()?, first.next()?);
    if first.next().is_some() || !matches!(version, "HTTP/1.1" | "HTTP/1.0") {
        return None;
    }
    let plain = |text: &str| text.bytes().all(|b| (0x21..0x7f).contains(&b));
    if method.is_empty() || !method.bytes().all(|b| b.is_ascii_uppercase()) {
        return None;
    }
    // Only a path of this server: no proxy's whole address, no `*`.
    if !target.starts_with('/') || target.starts_with("//") || !plain(target) {
        return None;
    }
    let mut headers: Vec<(String, String)> = Vec::new();
    for line in lines {
        let (name, value) = line.split_once(':')?;
        let token = |b: u8| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b);
        if name.is_empty() || !name.bytes().all(token) || headers.len() == MAX_HEADERS {
            return None;
        }
        let (name, value) = (name.to_ascii_lowercase(), value.trim());
        if value.bytes().any(|b| b < 0x20 && b != b'\t') {
            return None;
        }
        // Whoever stands between two readings of a request must find one.
        let single = matches!(
            name.as_str(),
            "host" | "content-length" | "transfer-encoding" | "origin"
        );
        if single && headers.iter().any(|(n, _)| *n == name) {
            return None;
        }
        headers.push((name, value.to_owned()));
    }
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    Some(Request {
        method: method.to_owned(),
        path: path.to_owned(),
        query: query.to_owned(),
        until: Instant::now() + HEAD_TIME,
        headers,
        rest,
        from,
    })
}

/// The value of `name` in a query or a form's body, decoded; the first.
pub fn field(text: &str, name: &str) -> Option<String> {
    text.split('&').find_map(|pair| {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        (key == name).then(|| percent_decode(&value.replace('+', " ")))
    })
}

/// A form's fields, decoded, in their order.
pub fn form(text: &str) -> Vec<(String, String)> {
    (text.split('&').filter(|part| !part.is_empty()))
        .map(|part| part.split_once('=').unwrap_or((part, "")))
        .map(|(name, value)| (percent_decode(name), percent_decode(value)))
        .collect()
}

/// `%XX` put back; what is no such thing stays as it is.
pub fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let hex = |i: usize| (*bytes.get(i)? as char).to_digit(16);
        match (bytes[at], hex(at + 1), hex(at + 2)) {
            (b'%', Some(high), Some(low)) => {
                out.push((high * 16 + low) as u8);
                at += 3;
            }
            (byte, ..) => {
                out.push(byte);
                at += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Everything but unreserved characters as `%XX`.
pub fn percent_encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// An answer, whole.
#[derive(Clone, Debug)]
pub struct Answer {
    pub status: u16,
    pub kind: &'static str,
    /// Headers of its own, each a full line without its end.
    pub headers: Vec<String>,
    pub body: Vec<u8>,
}

impl Answer {
    pub fn json(status: u16, body: &Value) -> Self {
        Self::new(status, "application/json", body.to_string())
    }

    pub fn error(status: u16, said: &str) -> Self {
        Self::json(status, &json!({ "error": said }))
    }

    pub fn text(status: u16, said: &str) -> Self {
        Self::new(status, "text/plain; charset=utf-8", said)
    }

    /// A page of the hub's own: never in another's frame, and able to load
    /// nothing from anywhere else.
    pub fn page(status: u16, html: &str) -> Self {
        Self::new(status, "text/html; charset=utf-8", html)
            .with("X-Frame-Options: DENY")
            .with(
                "Content-Security-Policy: default-src 'none'; style-src 'unsafe-inline'; img-src 'self' data:; base-uri 'none'; form-action 'none'; frame-ancestors 'none'",
            )
    }

    /// The page with all cameras: as [`Self::page`], with a script of its
    /// own, and what it shows from this hub alone.
    pub fn cameras(html: &str) -> Self {
        Self::new(200, "text/html; charset=utf-8", html)
            .with("X-Frame-Options: DENY")
            .with(
                "Content-Security-Policy: default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; connect-src 'self'; img-src 'self'; frame-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'",
            )
    }

    /// The page that plays one camera, in the frame the apps or this hub's
    /// own page give it: so nothing is said of who may frame it. Its
    /// script is its own and it reaches this hub alone, at the `host` it was
    /// asked for by; older web views do not count a WebSocket to 'self'.
    pub fn player(html: &str, host: &str) -> Self {
        let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':');
        let sockets = match !host.is_empty() && host.len() <= 255 && host.chars().all(plain) {
            true => format!(" ws://{host} wss://{host}"),
            false => String::new(),
        };
        Self::new(200, "text/html; charset=utf-8", html).with(format!(
            "Content-Security-Policy: default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; connect-src 'self'{sockets}; media-src blob:; base-uri 'none'; form-action 'none'",
        ))
    }

    pub fn new(status: u16, kind: &'static str, body: impl Into<Vec<u8>>) -> Self {
        Self {
            status,
            kind,
            headers: Vec::new(),
            body: body.into(),
        }
    }

    pub fn with(mut self, header: impl Into<String>) -> Self {
        self.headers.push(header.into());
        self
    }

    /// Writes it, without the body when `head_only`.
    pub fn send(&self, stream: &mut TcpStream, head_only: bool) -> std::io::Result<()> {
        let mut head = head_of(self.status, self.kind, &self.headers);
        head.push_str(&format!("Content-Length: {}\r\n\r\n", self.body.len()));
        stream.set_write_timeout(Some(SEND_TIME))?;
        let mut whole = head.into_bytes();
        if !head_only {
            whole.extend_from_slice(&self.body);
        }
        stream.write_all(&whole)?;
        stream.flush()
    }
}

/// The start of an answer's head: without its length and without its end.
pub fn head_of(status: u16, kind: &str, headers: &[String]) -> String {
    let mut head = format!("HTTP/1.1 {status} {}\r\n", reason(status));
    head.push_str(
        "Connection: close\r\nX-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\n",
    );
    if !headers.iter().any(|h| h.starts_with("Cache-Control:")) {
        head.push_str("Cache-Control: no-store\r\n");
    }
    if !kind.is_empty() {
        head.push_str(&format!("Content-Type: {kind}\r\n"));
    }
    for header in headers {
        head.push_str(header);
        head.push_str("\r\n");
    }
    head
}

fn reason(status: u16) -> &'static str {
    match status {
        101 => "Switching Protocols",
        200 => "OK",
        202 => "Accepted",
        206 => "Partial Content",
        302 => "Found",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        409 => "Conflict",
        411 => "Length Required",
        413 => "Content Too Large",
        415 => "Unsupported Media Type",
        416 => "Range Not Satisfiable",
        421 => "Misdirected Request",
        429 => "Too Many Requests",
        431 => "Request Header Fields Too Large",
        501 => "Not Implemented",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        _ => "",
    }
}

/// A `data:` URL's picture. Only what is a picture, so that no printer can
/// have the hub serve a page.
pub fn decoded(url: &str) -> Option<(Vec<u8>, &'static str)> {
    let (kind, data) = url.strip_prefix("data:")?.split_once(";base64,")?;
    let kind = ["image/png", "image/jpeg", "image/webp"]
        .into_iter()
        .find(|k| *k == kind)?;
    Some((base64(data)?, kind))
}

/// What a request to open a WebSocket is answered with; None when it is no
/// such request (RFC 6455, 4.2.1).
pub fn socket_accept(request: &Request) -> Option<String> {
    let says = |name: &str, what: &str| {
        (request.header(name).unwrap_or_default().split(','))
            .any(|one| one.trim().eq_ignore_ascii_case(what))
    };
    let key = request.header("sec-websocket-key")?;
    let is_one = request.method == "GET"
        && says("upgrade", "websocket")
        && says("connection", "upgrade")
        && request.header("sec-websocket-version") == Some("13")
        && base64(key).is_some_and(|key| key.len() == 16);
    is_one.then(|| tungstenite::handshake::derive_accept_key(key.as_bytes()))
}

/// What base64 stands for.
pub fn base64(data: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(data.len() / 4 * 3);
    let (mut held, mut bits) = (0u32, 0);
    for byte in data.bytes().filter(|byte| *byte != b'=') {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        held = (held << 6 | u32::from(value)) & 0xffff;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((held >> bits) as u8);
        }
    }
    Some(out)
}

/// A request as if it came from `from`, for a test.
#[cfg(test)]
pub(crate) fn request(head: &str, from: &str) -> Request {
    let from = SocketAddr::new(from.parse().unwrap(), 50_000);
    parse(head.as_bytes(), Vec::new(), from).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read_text(text: &str) -> Option<Request> {
        parse(text.as_bytes(), Vec::new(), "127.0.0.1:9".parse().unwrap())
    }

    #[test]
    fn a_request_is_read_whole_or_not_at_all() {
        let read = read_text("GET /r/abc/events?since=12&x=a%20b+c HTTP/1.1\r\nHost: 127.0.0.1:9\r\nCookie: a=1; rt=tok").unwrap();
        assert_eq!(
            (read.method.as_str(), read.path.as_str()),
            ("GET", "/r/abc/events")
        );
        assert_eq!(read.asked("since").as_deref(), Some("12"));
        assert_eq!(read.asked("x").as_deref(), Some("a b c"));
        assert_eq!(read.asked("y"), None);
        for bad in [
            "",
            "GET /",
            "GET / HTTP/2",
            "get / HTTP/1.1",
            "GET http://other/ HTTP/1.1",
            "GET //other/ HTTP/1.1",
            "GET /a b HTTP/1.1",
            "GET / HTTP/1.1\r\nno colon",
            "GET / HTTP/1.1\r\nBad Name: x",
            "GET / HTTP/1.1\r\nHost: a\r\nHost: b",
            "POST / HTTP/1.1\r\nContent-Length: 1\r\ncontent-length: 2",
            "GET / HTTP/1.1\r\nX: a\nInjected: b",
        ] {
            assert!(read_text(bad).is_none(), "{bad:?}");
        }
    }

    #[test]
    fn a_body_says_how_long_it_is() {
        let length = |headers: &str| {
            read_text(&format!("POST / HTTP/1.1\r\n{headers}"))
                .unwrap()
                .length()
        };
        assert_eq!(length("Host: a"), Ok(0));
        assert_eq!(length("Content-Length: 17"), Ok(17));
        assert_eq!(length("Content-Length: -1"), Err(Refusal::Bad));
        assert_eq!(length("Content-Length: +1"), Err(Refusal::Bad));
        assert_eq!(
            length("Content-Length: 99999999999999999999999"),
            Err(Refusal::BodyTooLarge)
        );
        assert_eq!(
            length("Transfer-Encoding: chunked"),
            Err(Refusal::LengthRequired)
        );
    }

    #[test]
    fn percent_codes_go_both_ways() {
        assert_eq!(percent_encode("sm:U1 #2/é"), "sm%3AU1%20%232%2F%C3%A9");
        assert_eq!(percent_decode("sm%3AU1%20%232%2F%C3%A9"), "sm:U1 #2/é");
        assert_eq!(percent_decode("100%"), "100%");
        assert_eq!(percent_decode("%zz%4"), "%zz%4");
    }

    #[test]
    fn only_a_picture_is_served_as_one() {
        let png = "data:image/png;base64,iVBORw0KGgo=";
        let (bytes, kind) = decoded(png).unwrap();
        assert_eq!(
            (bytes.as_slice(), kind),
            (&b"\x89PNG\r\n\x1a\n"[..], "image/png")
        );
        assert!(decoded("data:text/html;base64,PGI+").is_none());
        assert!(decoded("data:image/png;base64,<b>").is_none());
        assert!(decoded("http://x/").is_none());
    }
}
