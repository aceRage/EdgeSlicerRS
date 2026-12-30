//! JSON-RPC 2.0 and the methods of the Model Context Protocol, both the
//! revisions with a handshake and the stateless one (McpProtocol.cpp),
//! apart from HTTP and from what the tools do.

use serde_json::{Value, json};

use super::{Mcp, Reply};

const MODERN: &str = "2026-07-28";
const LEGACY: [&str; 2] = ["2025-11-25", "2025-06-18"];
const META_VERSION: &str = "io.modelcontextprotocol/protocolVersion";
const META_SERVER: &str = "io.modelcontextprotocol/serverInfo";
/// In a call's `_meta`: its numbers whole, not rounded to what they say.
const EXACT: &str = "orcaslicer/exact_numbers";
const LIST_TTL_MS: u64 = 300_000;
/// How deep a message may nest: read before it is parsed.
const DEEPEST: usize = 64;

const PARSE: i64 = -32700;
const INVALID_REQUEST: i64 = -32600;
const NO_METHOD: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;
const HEADER_MISMATCH: i64 = -32020;
const NO_SUCH_VERSION: i64 = -32022;

/// One message posted, with the headers the protocol checks.
#[derive(Debug, Default)]
pub struct Post {
    pub body: Vec<u8>,
    pub version: Option<String>,
    pub method: Option<String>,
    pub name: Option<String>,
}

/// The status, and the body where there is one.
type Answer = (u16, Option<Value>);

fn wrong(status: u16, id: &Value, code: i64, message: &str, data: Option<Value>) -> Answer {
    let mut error = json!({ "code": code, "message": message });
    if let Some(data) = data {
        error["data"] = data;
    }
    (
        status,
        Some(json!({ "jsonrpc": "2.0", "id": id, "error": error })),
    )
}

fn right(id: &Value, result: Value) -> Answer {
    (
        200,
        Some(json!({ "jsonrpc": "2.0", "id": id, "result": result })),
    )
}

/// Whether the text opens more brackets inside one another than [`DEEPEST`].
fn too_deep(text: &[u8]) -> bool {
    let (mut depth, mut string, mut escaped) = (0usize, false, false);
    for byte in text {
        if string {
            match byte {
                _ if escaped => escaped = false,
                b'\\' => escaped = true,
                b'"' => string = false,
                _ => {}
            }
        } else {
            match byte {
                b'"' => string = true,
                b'[' | b'{' => {
                    depth += 1;
                    if depth > DEEPEST {
                        return true;
                    }
                }
                b']' | b'}' => depth = depth.saturating_sub(1),
                _ => {}
            }
        }
    }
    false
}

/// A number as a client reads it (`reply_number`): four decimals, or three
/// digits where that is more; the rest is noise.
fn rounded(value: f64) -> f64 {
    let size = value.abs();
    if !value.is_finite() || size >= 1e11 {
        return value;
    }
    if size < 1e-9 {
        return 0.0;
    }
    let decimals = if size >= 0.1 {
        4
    } else {
        (2 - size.log10().floor() as i32).max(4)
    };
    let scale = 10f64.powi(decimals);
    (value * scale).round() / scale + 0.0
}

fn round_all(value: &mut Value) {
    match value {
        Value::Number(number) if number.is_f64() => {
            if let Some(plain) = number.as_f64().map(rounded) {
                *value = json!(plain);
            }
        }
        Value::Array(items) => items.iter_mut().for_each(round_all),
        Value::Object(items) => items.values_mut().for_each(round_all),
        _ => {}
    }
}

/// A tool's outcome as MCP gives it (`result_to_json`).
fn result(outcome: Result<Reply, super::Fail>, exact: bool) -> Value {
    let written = |mut data: Value| {
        if !exact {
            round_all(&mut data);
        }
        data.to_string()
    };
    match outcome {
        Ok(reply) => {
            let mut content = vec![json!({ "type": "text", "text": written(reply.data) })];
            content.extend(reply.content);
            json!({ "content": content })
        }
        Err(fail) => json!({
            "content": [{ "type": "text", "text": format!("{}\n{}", fail.message, written(fail.data)) }],
            "isError": true,
        }),
    }
}

/// The plain value of an `Mcp-Name` header, or of its `=?base64?...?=` form
/// (`decode_header_value`).
fn header_value(value: &str) -> String {
    let Some(coded) = value
        .strip_prefix("=?base64?")
        .and_then(|rest| rest.strip_suffix("?="))
    else {
        return value.to_owned();
    };
    let (mut held, mut bits, mut out) = (0u32, 0, Vec::new());
    for byte in coded.bytes() {
        let six = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => continue,
        };
        held = (held << 6) | u32::from(six);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((held >> bits) as u8);
            held &= (1 << bits) - 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Answers one message (`handle_post`).
pub fn answer(mcp: &std::sync::Arc<Mcp>, post: &Post) -> Answer {
    let none = Value::Null;
    if too_deep(&post.body) {
        let text = format!("The message nests arrays and objects more than {DEEPEST} deep");
        return wrong(400, &none, INVALID_REQUEST, &text, None);
    }
    let Ok(message) = serde_json::from_slice::<Value>(&post.body) else {
        return wrong(400, &none, PARSE, "Parse error", None);
    };
    if message.is_array() {
        return wrong(
            400,
            &none,
            INVALID_REQUEST,
            "Batches are not supported",
            None,
        );
    }
    if message["jsonrpc"] != "2.0" {
        return wrong(
            400,
            &none,
            INVALID_REQUEST,
            "Not a JSON-RPC 2.0 message",
            None,
        );
    }
    let Some(method) = message["method"].as_str() else {
        if message.get("result").is_some() || message.get("error").is_some() {
            return (202, None);
        }
        return wrong(400, &none, INVALID_REQUEST, "Missing method", None);
    };
    // What needs no answer is taken silently.
    let Some(id) = message.get("id") else {
        return (202, None);
    };
    if !(id.is_string() || id.is_i64() || id.is_u64()) {
        return wrong(
            400,
            &none,
            INVALID_REQUEST,
            "id must be a string or an integer",
            None,
        );
    }
    let empty = json!({});
    let params = match message.get("params") {
        None => &empty,
        Some(params) if params.is_object() => params,
        Some(_) => return wrong(200, id, INVALID_PARAMS, "params must be an object", None),
    };
    let key = match method {
        "resources/read" => Some("uri"),
        "tools/call" | "prompts/get" => Some("name"),
        _ => None,
    };
    if let Some(key) = key
        && params.get(key).is_some_and(|value| !value.is_string())
    {
        return wrong(
            200,
            id,
            INVALID_PARAMS,
            &format!("{key} must be a string"),
            None,
        );
    }
    let modern = params.get("_meta").and_then(|meta| meta.get(META_VERSION));
    if let Some(version) = modern {
        let named = key.map(|key| params[key].as_str().unwrap_or_default());
        if let Some(refused) = modern_headers(version, id, method, named, post) {
            return refused;
        }
    } else if method != "initialize"
        && let Some(version) = &post.version
        && !LEGACY.contains(&version.as_str())
    {
        return wrong(
            400,
            id,
            INVALID_REQUEST,
            &format!("Unsupported MCP-Protocol-Version: {version}"),
            Some(json!({ "supported": LEGACY })),
        );
    }
    let modern = modern.is_some();
    let done = |mut result: Value| {
        if modern {
            result["resultType"] = json!("complete");
        }
        right(id, result)
    };
    let server =
        || json!({ "name": "edgeslicer-rs", "title": "EdgeSlicerRS", "version": super::version() });
    match method {
        "initialize" if !modern => {
            let asked = params["protocolVersion"].as_str().unwrap_or_default();
            let version = LEGACY
                .iter()
                .find(|one| **one == asked)
                .unwrap_or(&LEGACY[0]);
            done(json!({
                "protocolVersion": version,
                "capabilities": { "tools": { "listChanged": false } },
                "serverInfo": server(),
                "instructions": super::INSTRUCTIONS,
            }))
        }
        "server/discover" if modern => done(json!({
            "supportedVersions": supported(),
            "capabilities": { "tools": {} },
            "_meta": { META_SERVER: server() },
            "instructions": super::INSTRUCTIONS,
            "ttlMs": LIST_TTL_MS,
            "cacheScope": "public",
        })),
        "ping" => done(json!({})),
        "tools/list" => {
            let mut result = json!({ "tools": mcp.catalogue.listed() });
            if modern {
                result["ttlMs"] = json!(LIST_TTL_MS);
                result["cacheScope"] = json!("public");
            }
            done(result)
        }
        "tools/call" => {
            let name = params["name"].as_str().unwrap_or_default();
            let Some(tool) = mcp.catalogue.find(name) else {
                let near = mcp.catalogue.similar(name);
                let mut data = json!({ "name": name });
                if !near.is_empty() {
                    data["did_you_mean"] = json!(near);
                }
                let text = mcp.catalogue.unknown(name);
                return wrong(200, id, INVALID_PARAMS, &text, Some(data));
            };
            let exact = params["_meta"][EXACT] == true;
            let args = match params.get("arguments") {
                None | Some(Value::Null) => json!({}),
                Some(args) => args.clone(),
            };
            done(result(mcp.call(tool, args), exact))
        }
        _ => {
            let status = if modern { 404 } else { 200 };
            wrong(
                status,
                id,
                NO_METHOD,
                &format!("Method not found: {method}"),
                None,
            )
        }
    }
}

fn supported() -> Vec<&'static str> {
    std::iter::once(MODERN).chain(LEGACY).collect()
}

/// What the stateless revision asks of the headers (`handle_modern`).
fn modern_headers(
    version: &Value,
    id: &Value,
    method: &str,
    named: Option<&str>,
    post: &Post,
) -> Option<Answer> {
    if version != MODERN {
        let data = json!({ "supported": supported(), "requested": version });
        return Some(wrong(
            400,
            id,
            NO_SUCH_VERSION,
            "Unsupported protocol version",
            Some(data),
        ));
    }
    let pairs = [
        ("MCP-Protocol-Version", &post.version, Some(MODERN)),
        ("Mcp-Method", &post.method, Some(method)),
        ("Mcp-Name", &post.name, named),
    ];
    for (header, given, wanted) in pairs {
        let Some(wanted) = wanted else { continue };
        let text = match given.as_deref().map(header_value) {
            None => format!("Header mismatch: {header} header is required"),
            Some(given) if given != wanted => format!(
                "Header mismatch: {header} header value '{given}' does not match body value '{wanted}'"
            ),
            Some(_) => continue,
        };
        return Some(wrong(400, id, HEADER_MISMATCH, &text, None));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_say_what_they_mean() {
        for (given, wanted) in [
            (60.001007080078125, 60.001),
            (134.99999999999994, 135.0),
            (4.440892098500626e-16, 0.0),
            (1.5e-5, 1.5e-5),
            (0.000_123_456, 0.000_123),
            (-0.0, 0.0),
            (1e12 + 0.123_456, 1e12 + 0.123_456),
        ] {
            assert_eq!(rounded(given), wanted, "{given}");
        }
        let mut value = json!({ "a": [1, 0.300_000_01], "b": "0.30000001" });
        round_all(&mut value);
        assert_eq!(value, json!({ "a": [1, 0.3], "b": "0.30000001" }));
    }

    #[test]
    fn a_coded_header_is_read() {
        assert_eq!(header_value("app_state"), "app_state");
        assert_eq!(header_value("=?base64?YXBwX3N0YXRl?="), "app_state");
        assert_eq!(header_value("=?base64?YXA=?="), "ap");
    }

    #[test]
    fn nesting_is_counted_outside_strings() {
        assert!(!too_deep(&[b'['; 64]));
        assert!(too_deep(&[b'['; 65]));
        let quoted = format!("\"{}\"", "[".repeat(200));
        assert!(!too_deep(quoted.as_bytes()));
    }
}
