//! The endpoint over HTTP: this computer alone, a token on every call, and
//! nothing a page of another site open in a browser could reach
//! (McpHttpServer.cpp).

use std::{
    io::Read,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

use serde_json::json;
use tiny_http::{Header, Method, Request, Response, Server};

use super::{Mcp, protocol};

/// The longest message taken.
const LONGEST: usize = 8 << 20;
/// The most calls answered at once.
const MOST: usize = 64;

/// What decides whether a request is answered at all.
#[derive(Clone, Debug, Default)]
struct Asked<'a> {
    method: &'a str,
    target: &'a str,
    host: &'a str,
    origin: Option<&'a str>,
    kind: &'a str,
    authorization: &'a str,
    length: usize,
}

/// `http://localhost[:port]` or `http://127.0.0.1[:port]`, https too
/// (`is_loopback_origin`).
fn local_origin(origin: &str) -> bool {
    let origin = origin.trim().to_ascii_lowercase();
    let Some(rest) = (origin.strip_prefix("http://")).or_else(|| origin.strip_prefix("https://"))
    else {
        return false;
    };
    let (host, port) = rest.split_once(':').unwrap_or((rest, "0"));
    matches!(host, "localhost" | "127.0.0.1") && port.parse::<u16>().is_ok()
}

/// Whether two texts are the same, in a time that does not say where they
/// differ.
fn same(a: &[u8], b: &[u8]) -> bool {
    let longest = a.len().max(b.len());
    let mut apart = usize::from(a.len() != b.len());
    for at in 0..longest {
        let left = a.get(at).copied().unwrap_or(0);
        let right = b.get(at).copied().unwrap_or(0);
        apart |= usize::from(left ^ right);
    }
    apart == 0
}

/// Why a request is refused, or nothing (`validate_request`).
fn refused(asked: &Asked, port: u16, token: &str) -> Option<(u16, &'static str)> {
    if asked.target.split('?').next() != Some("/mcp") {
        return Some((404, "Not found"));
    }
    if asked.method != "POST" {
        return Some((405, "Only POST is supported on this endpoint"));
    }
    let host = asked.host.trim().to_ascii_lowercase();
    if host != format!("127.0.0.1:{port}") && host != format!("localhost:{port}") {
        return Some((403, "Host header must name this loopback endpoint"));
    }
    if asked.origin.is_some_and(|origin| !local_origin(origin)) {
        return Some((403, "Origin not allowed"));
    }
    let given = asked.authorization.trim();
    let bearer = given
        .get(..7)
        .is_some_and(|word| word.eq_ignore_ascii_case("bearer "));
    if !bearer || !same(given[7..].trim().as_bytes(), token.as_bytes()) {
        return Some((401, "Missing or invalid bearer token"));
    }
    let kind = asked.kind.split(';').next().unwrap_or_default().trim();
    if !kind.eq_ignore_ascii_case("application/json") {
        return Some((415, "Content-Type must be application/json"));
    }
    if asked.length > LONGEST {
        return Some((413, "Request body too large"));
    }
    None
}

fn header<'a>(request: &'a Request, name: &'static str) -> Option<&'a str> {
    (request.headers().iter())
        .find(|header| header.field.equiv(name))
        .map(|header| header.value.as_str())
}

fn respond(request: Request, status: u16, body: Option<String>) {
    let plain = |name: &str, value: &str| Header::from_bytes(name, value).expect("a plain header");
    let mut response = Response::from_string(body.clone().unwrap_or_default())
        .with_status_code(status)
        .with_header(plain("Cache-Control", "no-store"));
    // tiny_http's text type gives way to what is sent.
    if body.is_some() {
        response = response.with_header(plain("Content-Type", "application/json"));
    }
    match status {
        405 => response = response.with_header(plain("Allow", "POST")),
        401 => response = response.with_header(plain("WWW-Authenticate", "Bearer")),
        _ => {}
    }
    let _ = request.respond(response);
}

fn error(message: &str) -> Option<String> {
    let error = json!({ "code": -32600, "message": message });
    Some(json!({ "jsonrpc": "2.0", "error": error }).to_string())
}

fn answer(mut request: Request, mcp: &Arc<Mcp>) {
    let method = match request.method() {
        Method::Post => "POST",
        _ => "",
    };
    let asked = Asked {
        method,
        target: request.url(),
        host: header(&request, "Host").unwrap_or_default(),
        origin: header(&request, "Origin").filter(|origin| !origin.is_empty()),
        kind: header(&request, "Content-Type").unwrap_or_default(),
        authorization: header(&request, "Authorization").unwrap_or_default(),
        length: request.body_length().unwrap_or(0),
    };
    if let Some((status, message)) = refused(&asked, mcp.port, &mcp.token) {
        return respond(request, status, error(message));
    }
    let own = |name| header(&request, name).map(str::to_owned);
    let mut post = protocol::Post {
        version: own("MCP-Protocol-Version"),
        method: own("Mcp-Method"),
        name: own("Mcp-Name"),
        body: Vec::new(),
    };
    let read = (request.as_reader().take(LONGEST as u64 + 1)).read_to_end(&mut post.body);
    if read.is_err() || post.body.len() > LONGEST {
        return respond(request, 413, error("Request body too large"));
    }
    let (status, body) = protocol::answer(mcp, &post);
    respond(request, status, body.map(|body| body.to_string()));
}

/// Answers until the endpoint is closed ([`Server::unblock`]).
pub fn serve(server: &Server, mcp: &Arc<Mcp>) {
    let answering = Arc::new(AtomicUsize::new(0));
    for request in server.incoming_requests() {
        if answering.fetch_add(1, Ordering::SeqCst) >= MOST {
            answering.fetch_sub(1, Ordering::SeqCst);
            respond(request, 503, error("Too many calls at once"));
            continue;
        }
        let (mcp, busy) = (mcp.clone(), answering.clone());
        std::thread::spawn(move || {
            answer(request, &mcp);
            busy.fetch_sub(1, Ordering::SeqCst);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_local_call_with_the_token_is_answered() {
        let right = Asked {
            method: "POST",
            target: "/mcp",
            host: "127.0.0.1:5000",
            origin: None,
            kind: "application/json; charset=utf-8",
            authorization: "Bearer secret",
            length: 10,
        };
        let status = |asked: Asked| refused(&asked, 5000, "secret").map(|(status, _)| status);
        assert_eq!(status(right.clone()), None);
        let with = |change: &dyn Fn(&mut Asked<'static>)| {
            let mut asked = Asked {
                host: "LOCALHOST:5000",
                origin: Some("http://localhost:8080"),
                ..Asked {
                    target: "/mcp",
                    method: "POST",
                    kind: "application/json",
                    authorization: "bearer  secret",
                    ..Asked::default()
                }
            };
            change(&mut asked);
            status(asked)
        };
        assert_eq!(with(&|_| {}), None);
        assert_eq!(with(&|asked| asked.target = "/"), Some(404));
        assert_eq!(with(&|asked| asked.method = "GET"), Some(405));
        for host in ["", "127.0.0.1", "127.0.0.1:5001", "example.com:5000"] {
            assert_eq!(with(&|asked| asked.host = host), Some(403), "{host}");
        }
        for origin in [
            "null",
            "http://example.com",
            "http://localhost.example.com",
            "http://127.0.0.1:x",
            "file://",
        ] {
            assert_eq!(
                with(&|asked| asked.origin = Some(origin)),
                Some(403),
                "{origin}"
            );
        }
        for given in [
            "",
            "secret",
            "Bearer",
            "Bearer ",
            "Bearer secre",
            "Bearer secretx",
            "Basic secret",
            "Bearéé",
        ] {
            assert_eq!(
                with(&|asked| asked.authorization = given),
                Some(401),
                "{given}"
            );
        }
        assert_eq!(with(&|asked| asked.kind = "text/plain"), Some(415));
        assert_eq!(with(&|asked| asked.length = LONGEST + 1), Some(413));
    }
}
