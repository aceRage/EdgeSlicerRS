//! The endpoint as a client meets it, over HTTP, on a session of its own.

use std::{io::Read, sync::Arc, time::Duration};

use serde_json::{Value, json};

use super::{Mcp, guard::Launch};
use crate::api::Session;

mod page;
mod pretend;
mod tools;

pub struct Copy {
    pub mcp: Arc<Mcp>,
    pub dir: tempfile::TempDir,
}

impl Drop for Copy {
    fn drop(&mut self) {
        self.mcp.close();
    }
}

pub fn copy() -> Copy {
    let dir = tempfile::tempdir().unwrap();
    let datadir = dir.path().join("data");
    let session = Arc::new(Session::with_settings(None, Some(datadir.clone())));
    let launch = Launch {
        datadir,
        port: 0,
        instance: None,
        serve: None,
        model: None,
    };
    let mcp = Mcp::start(session, &launch).unwrap();
    Copy { mcp, dir }
}

impl Copy {
    /// The tool's answer, which must be one.
    pub fn done(&self, tool: &str, args: Value) -> Value {
        let given = args.to_string();
        self.call(tool, args)
            .unwrap_or_else(|refused| panic!("{tool} {given}: {refused}"))
    }

    /// The code the tool refuses with.
    pub fn code(&self, tool: &str, args: Value) -> String {
        let given = args.to_string();
        let refused = self.call(tool, args).expect_err(&format!("{tool} {given}"));
        refused["code"].as_str().unwrap_or("none").to_owned()
    }

    pub fn post(&self, headers: &[(&str, &str)], body: &str) -> (u16, Value) {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .proxy(None)
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(60)))
            .build()
            .into();
        let mut request = agent
            .post(self.mcp.url())
            .header("Content-Type", "application/json")
            .header("Authorization", format!("Bearer {}", self.mcp.token));
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let mut answer = request.send(body).unwrap();
        let mut text = String::new();
        (answer.body_mut().as_reader())
            .read_to_string(&mut text)
            .unwrap();
        (
            answer.status().as_u16(),
            serde_json::from_str(&text).unwrap_or_default(),
        )
    }

    pub fn ask(&self, method: &str, params: Value) -> Value {
        let body = json!({ "jsonrpc": "2.0", "id": 7, "method": method, "params": params });
        let (status, answer) = self.post(&[], &body.to_string());
        assert_eq!((status, &answer["id"]), (200, &json!(7)), "{answer}");
        answer
    }

    /// A tool's answer, or its refusal's data.
    pub fn call(&self, tool: &str, args: Value) -> Result<Value, Value> {
        let answer = self.ask("tools/call", json!({ "name": tool, "arguments": args }));
        let result = &answer["result"];
        let text = result["content"][0]["text"]
            .as_str()
            .unwrap_or_else(|| panic!("{tool}: {answer}"));
        if result["isError"] == true {
            let (message, data) = text.rsplit_once('\n').unwrap();
            let mut data: Value = serde_json::from_str(data).unwrap();
            data["message"] = json!(message);
            return Err(data);
        }
        Ok(serde_json::from_str(text).unwrap())
    }
}

#[test]
fn a_client_finds_the_endpoint_and_its_tools() {
    let copy = copy();
    let file = copy.dir.path().join("data/mcp/server.json");
    let about: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    assert_eq!(about["port"], json!(copy.mcp.port));
    assert_eq!(about["url"], json!(copy.mcp.url()));
    assert_eq!(about["token"], json!(copy.mcp.token));
    #[cfg(unix)]
    for (path, mode) in [
        ("data/mcp", 0o700),
        ("data/mcp/server.json", 0o600),
        ("data/mcp/token", 0o600),
    ] {
        use std::os::unix::fs::PermissionsExt;
        let held = std::fs::metadata(copy.dir.path().join(path)).unwrap();
        assert_eq!(held.permissions().mode() & 0o777, mode, "{path}");
    }

    let hello = copy.ask("initialize", json!({ "protocolVersion": "2025-06-18" }));
    assert_eq!(hello["result"]["protocolVersion"], "2025-06-18");
    let hello = copy.ask("initialize", json!({ "protocolVersion": "1999-01-01" }));
    assert_eq!(hello["result"]["protocolVersion"], "2025-11-25");
    assert_eq!(copy.ask("ping", json!({}))["result"], json!({}));
    let tools = copy.ask("tools/list", json!({}));
    let tools = tools["result"]["tools"].as_array().unwrap();
    assert_eq!(tools[0]["name"], "app_state");
    assert_eq!(tools.len() + copy.mcp.catalogue.later().len(), 80);
    let wrong = copy.ask("tools/call", json!({ "name": "app_stat" }));
    assert_eq!(wrong["error"]["code"], -32602);
    assert_eq!(wrong["error"]["data"]["did_you_mean"][0], "app_state");
    assert_eq!(copy.ask("no/such", json!({}))["error"]["code"], -32601);

    copy.mcp.close();
    assert!(!file.exists());
}

#[test]
fn messages_that_are_none_are_refused() {
    let copy = copy();
    for (body, status, code) in [
        ("{", 400, -32700),
        ("[]", 400, -32600),
        ("{}", 400, -32600),
        (r#"{"jsonrpc":"2.0","id":1}"#, 400, -32600),
        (
            r#"{"jsonrpc":"2.0","id":null,"method":"ping"}"#,
            400,
            -32600,
        ),
        (
            r#"{"jsonrpc":"2.0","id":1,"method":"ping","params":[]}"#,
            200,
            -32602,
        ),
        (
            r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":3}}"#,
            200,
            -32602,
        ),
    ] {
        let (given, answer) = copy.post(&[], body);
        assert_eq!(
            (given, &answer["error"]["code"]),
            (status, &json!(code)),
            "{body}"
        );
    }
    // A notification is taken without an answer.
    let (status, _) = copy.post(
        &[],
        r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
    );
    assert_eq!(status, 202);
    let ping = r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#;
    assert_eq!(copy.post(&[("Origin", "http://example.com")], ping).0, 403);
    assert_eq!(
        copy.post(&[("MCP-Protocol-Version", "2024-01-01")], ping).0,
        400
    );
}

/// The stateless revision, whose headers repeat what the body says.
#[test]
fn the_stateless_revision_is_served() {
    let copy = copy();
    let body = json!({
        "jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": {
            "name": "app_log",
            "arguments": { "lines": 0 },
            "_meta": { "io.modelcontextprotocol/protocolVersion": "2026-07-28" },
        },
    })
    .to_string();
    let right = [
        ("MCP-Protocol-Version", "2026-07-28"),
        ("Mcp-Method", "tools/call"),
        ("Mcp-Name", "app_log"),
    ];
    let (status, answer) = copy.post(&right, &body);
    assert_eq!(status, 200);
    assert_eq!(answer["result"]["resultType"], "complete");
    // `lines` begins at 1.
    assert_eq!(answer["result"]["isError"], true);
    for missing in 0..right.len() {
        let mut headers = right.to_vec();
        headers.remove(missing);
        let (status, answer) = copy.post(&headers, &body);
        assert_eq!((status, &answer["error"]["code"]), (400, &json!(-32020)));
    }
}

#[test]
fn the_app_is_described_and_waited_for() {
    let copy = copy();
    let state = copy.call("app_state", json!({})).unwrap();
    assert_eq!(state["ready"], true);
    assert_eq!(state["objects"], 0);
    assert_eq!(state["project"]["dirty"], false);
    assert_eq!(state["tab"]["id"], "prepare");
    assert_eq!(state["mcp"]["port"], json!(copy.mcp.port));
    assert_eq!(copy.call("app_wait", json!({})).unwrap()["satisfied"], true);
    let waited = copy
        .call("app_wait", json!({ "for": "dialog", "timeout_s": 0.1 }))
        .unwrap();
    assert_eq!(waited["satisfied"], false);
    let refused = copy.call("app_wait", json!({ "job": "j9" })).unwrap_err();
    assert_eq!(refused["code"], "no_such_job");
    assert_eq!(
        copy.call("job_cancel", json!({})).unwrap()["was_running"],
        false
    );
    let refused = copy.call("job_cancel", json!({ "job": "j1" })).unwrap_err();
    assert_eq!(refused["code"], "not_running");
}

#[test]
fn a_link_in_the_folders_place_is_not_followed() {
    #[cfg(unix)]
    {
        let dir = tempfile::tempdir().unwrap();
        let (data, elsewhere) = (dir.path().join("data"), dir.path().join("elsewhere"));
        std::fs::create_dir(&data).unwrap();
        std::fs::create_dir(&elsewhere).unwrap();
        std::os::unix::fs::symlink(&elsewhere, data.join("mcp")).unwrap();
        let launch = Launch {
            datadir: data,
            port: 0,
            instance: None,
            serve: None,
            model: None,
        };
        assert!(super::mcp_folder(&launch).is_err());
        assert!(std::fs::read_dir(&elsewhere).unwrap().next().is_none());
    }
}
