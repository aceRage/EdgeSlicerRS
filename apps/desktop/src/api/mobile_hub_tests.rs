use super::*;

fn ask(session: &Session, name: &str, args: Value) -> Result<Value, String> {
    session.mobile_hub_json(name, &args)
}

#[test]
fn the_mobile_hub_is_off_until_the_person_turns_it_on() {
    let folder = tempfile::tempdir().unwrap();
    let session = || Session::with_settings(None, Some(folder.path().to_owned()));
    let first = session();
    first.mobile_hub.start();
    assert_eq!(ask(&first, "hub_asking", json!({})).unwrap()["open"], false);
    assert!(
        !folder.path().join("hub").exists(),
        "nothing is made before"
    );

    let state = ask(&first, "hub_state", json!({})).unwrap();
    assert_eq!(
        (&state["on"], &state["open"]),
        (&json!(false), &json!(false))
    );
    assert_eq!(
        (&state["link"], &state["code"]),
        (&Value::Null, &Value::Null)
    );

    let state = ask(&first, "hub_turn", json!({ "on": true })).unwrap();
    assert_eq!((&state["on"], &state["open"]), (&json!(true), &json!(true)));
    let link = state["link"].as_str().unwrap().to_owned();
    assert!(
        link.starts_with("http://127.0.0.1:"),
        "a test's hub is here alone"
    );
    assert!(state["code"].as_str().unwrap().starts_with("<svg "));
    assert_eq!(state["announced"], false);

    let state = ask(&first, "hub_new_link", json!({})).unwrap();
    assert_ne!(state["link"], json!(link));
    assert_eq!(state["push"]["available"], false, "a test notifies nobody");
    let state = ask(&first, "hub_notify", json!({ "on": false })).unwrap();
    assert_eq!(state["push"]["on"], false);
    let gone = ask(&first, "hub_decide", json!({ "id": "x", "allow": true }));
    assert!(gone.unwrap_err().contains("not waiting any more"));
    drop(first);

    // Left on, the app opens it when it starts.
    let second = session();
    second.mobile_hub.start();
    assert_eq!(ask(&second, "hub_asking", json!({})).unwrap()["open"], true);
    let state = ask(&second, "hub_turn", json!({ "on": false })).unwrap();
    assert_eq!(
        (&state["open"], &state["link"]),
        (&json!(false), &Value::Null)
    );
}

#[test]
fn a_session_without_a_folder_has_no_mobile_hub() {
    let session = Session::with_settings(None, None);
    session.mobile_hub.start();
    assert!(ask(&session, "hub_turn", json!({ "on": true })).is_err());
}

/// Asks the hub as a phone does.
fn phone(link: &str, path: &str) -> String {
    use std::io::{Read, Write};
    let (host, token) = (link.strip_prefix("http://").unwrap())
        .split_once('/')
        .unwrap();
    let mut stream = std::net::TcpStream::connect(host).unwrap();
    let token = token.trim_end_matches('/');
    write!(
        stream,
        "GET /{token}{path} HTTP/1.1\r\nHost: {host}\r\n\r\n"
    )
    .unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    answer.split_once("\r\n\r\n").unwrap().1.to_owned()
}

#[test]
fn a_phone_is_shown_the_printers_of_the_app_and_none_of_their_secrets() {
    use crate::hosts::kept::{Device, key_id, model_key};
    let folder = tempfile::tempdir().unwrap();
    let session = Session::with_settings(None, Some(folder.path().to_owned()));
    let session = Arc::new(session);
    let (printer, _state) = crate::hosts::mock::octoprint("octo-key-9034");
    let id = lock(&session.hosts.kept).new_id();
    lock(&session.bambu.kept)
        .set_host_secret(&key_id(&id), Some("octo-key-9034"))
        .unwrap();
    let device = Device {
        id: id.clone(),
        name: "Shed".into(),
        host_type: "octoprint".into(),
        print_host: printer.address(),
        printer_model: "Generic Printer".into(),
        has_key: true,
        ..Device::default()
    };
    lock(&session.hosts.kept)
        .put(&model_key("Generic Printer", ""), device)
        .unwrap();
    session.share_printers();
    let state = ask(&session, "hub_turn", json!({ "on": true })).unwrap();
    let link = state["link"].as_str().unwrap();
    let mut said = String::new();
    for _ in 0..200 {
        said = phone(link, "/summary");
        let summary: Value = serde_json::from_str(&said).unwrap();
        if summary["printers"][0]["online"] == true {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let summary: Value = serde_json::from_str(&said).unwrap();
    let row = &summary["printers"][0];
    assert_eq!(
        (&row["id"], &row["name"], &row["online"]),
        (&json!(id), &json!("Shed"), &json!(true))
    );
    for secret in ["octo-key-9034", &printer.address()] {
        assert!(!said.contains(secret));
    }
    session.stop_mobile_hub();
}

/// The first bytes of an answer that does not end.
fn begins(link: &str, path: &str, until: &[u8]) -> Vec<u8> {
    use std::io::{Read, Write};
    let (host, token) = (link.strip_prefix("http://").unwrap())
        .split_once('/')
        .unwrap();
    let mut stream = std::net::TcpStream::connect(host).unwrap();
    (stream.set_read_timeout(Some(std::time::Duration::from_secs(20)))).unwrap();
    let token = token.trim_end_matches('/');
    write!(
        stream,
        "GET /{token}{path} HTTP/1.1\r\nHost: {host}\r\n\r\n"
    )
    .unwrap();
    let (mut held, mut part) = (Vec::new(), [0; 1024]);
    while !held.windows(until.len()).any(|w| w == until) {
        match stream.read(&mut part) {
            Ok(0) | Err(_) => break,
            Ok(count) => held.extend_from_slice(&part[..count]),
        }
    }
    held
}

/// Through the app's own way to a Bambu Lab printer, with the mock bridge:
/// its camera's pictures, and never its serial number.
#[test]
fn a_bambu_printer_is_shown_with_its_camera_and_without_its_serial_number() {
    use super::super::device::tests::bambu_connected;
    use crate::ultranet::mock::{Mock, Setup};
    const SERIAL: &str = "01P09C470100142";
    let mock = Mock::new(Setup::later());
    let probe = bambu_connected(&mock);
    let session = &probe.session;
    // Nobody named it: the app keeps the serial number as its name.
    for printer in &mut lock(&session.bambu.kept).printers {
        printer.name = SERIAL.to_lowercase();
    }
    session.share_printers();
    let state = ask(session, "hub_turn", json!({ "on": true })).unwrap();
    let link = state["link"].as_str().unwrap();
    let mut said = String::new();
    let mut row = Value::Null;
    for _ in 0..200 {
        said = phone(link, "/summary");
        let summary: Value = serde_json::from_str(&said).unwrap();
        row = summary["printers"][0].clone();
        if row["online"] == true {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert_eq!(row["online"], true, "{said}");
    assert_eq!(row["name"], row["model"]);
    let id = row["id"].as_str().unwrap();
    assert!(id.starts_with("bambu-") && id.len() == 22, "{id}");
    assert_eq!(row["camera"], row["id"]);
    for path in ["/summary", "/state", "/events", "/pair"] {
        let said = phone(link, path).to_lowercase();
        assert!(!said.contains(&SERIAL.to_lowercase()), "{path}");
    }
    let picture = begins(link, &format!("/bambu?id={id}"), b"\xff\xd8\xff");
    let head = String::from_utf8_lossy(&picture).into_owned();
    assert!(
        head.starts_with("HTTP/1.1 200") && head.contains("multipart/x-mixed-replace"),
        "{head}"
    );
    assert!(head.contains("image/jpeg"), "{head}");
    session.stop_mobile_hub();
}
