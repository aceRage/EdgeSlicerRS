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

/// Remote access is off, wants the hub open first, and says what is missing
/// (a test never finds the person's own Tailscale).
#[test]
fn remote_access_is_off_and_says_what_it_needs() {
    let folder = tempfile::tempdir().unwrap();
    let session = Session::with_settings(None, Some(folder.path().to_owned()));
    let state = ask(&session, "hub_state", json!({})).unwrap();
    assert_eq!(
        (&state["remote"]["on"], &state["remote"]["state"]),
        (&json!(false), &json!("off"))
    );
    assert!(ask(&session, "hub_remote", json!({ "on": true })).is_err());
    ask(&session, "hub_turn", json!({ "on": true })).unwrap();
    let mut state = ask(&session, "hub_remote", json!({ "on": true })).unwrap();
    for _ in 0..200 {
        if state["remote"]["state"] != "looking" {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
        state = ask(&session, "hub_state", json!({})).unwrap();
    }
    let remote = &state["remote"];
    assert_eq!(
        (&remote["on"], &remote["state"]),
        (&json!(false), &json!("not_installed")),
        "{remote}"
    );
    let page = remote["action"]["page"].as_str().unwrap();
    assert!(
        page.starts_with("https://tailscale.com/download/"),
        "{page}"
    );
    session.stop_mobile_hub();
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

/// Tells the hub something as a phone does: the answer.
fn tells(link: &str, path: &str, form: &str) -> Value {
    use std::io::{Read, Write};
    let (host, token) = (link.strip_prefix("http://").unwrap())
        .split_once('/')
        .unwrap();
    let token = token.trim_end_matches('/');
    let mut stream = std::net::TcpStream::connect(host).unwrap();
    write!(
        stream,
        "POST /{token}{path} HTTP/1.1\r\nHost: {host}\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\n\r\n{form}",
        form.len()
    )
    .unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    serde_json::from_str(answer.split_once("\r\n\r\n").unwrap().1).unwrap()
}

/// A plate this app sent to a Bambu Lab printer: the phone is told its
/// objects from the file that went there, and the printer is told to leave
/// one out by its number.
#[test]
fn a_phone_skips_an_object_of_a_plate_the_app_sent_to_a_bambu_printer() {
    use super::super::bambu_lan::tests::{CODE, Probe};
    use crate::ultranet::mock::{Mock, Setup};
    let mock = Mock::new(Setup::default());
    let probe = Probe::new(Some(&mock));
    probe.add_printer(CODE);
    probe.connected();
    let session = &probe.session;
    let project = probe.sliced_for("Bambu Lab P1S 0.4 nozzle", "Bambu PLA Basic");
    // Two of it on the plate.
    let scene = probe.ask("scene", json!({ "project": project }));
    probe.ask(
        "scene_edit",
        json!({ "project": project, "op": "clone", "copies": [scene["placings"][0]["id"]], "arrange": true }),
    );
    probe.sliced_again(project);
    let sent = probe.ask(
        "bambu_send",
        json!({ "project": project, "options": { "use_ams": true }, "confirmed": "printer" }),
    );
    let end = probe.task_end(sent["task"].as_u64().unwrap_or_else(|| panic!("{sent}")));
    assert_eq!(end["ok"], true, "{end}");
    // The printer counts the layers of the file it was sent.
    let kept = std::fs::read(probe._dir.path().join("sent-objects.json")).unwrap();
    let kept: Value = serde_json::from_slice(&kept).unwrap();
    let layers = kept["jobs"][0]["layers"].as_i64().unwrap();
    assert!(layers > 1);
    lock(&mock.seen).total_layers = layers;
    mock.report(json!({ "total_layer_num": layers }));
    session.share_printers();
    let state = ask(session, "hub_turn", json!({ "on": true })).unwrap();
    let link = state["link"].as_str().unwrap();
    let row = probe.until("the print's objects", || {
        let summary: Value = serde_json::from_str(&phone(link, "/summary")).unwrap();
        let row = summary["printers"][0].clone();
        (row["skip_objects"]["available"] == true).then_some(row)
    });
    let (pid, id) = (std::process::id(), row["id"].as_str().unwrap());
    let objects = format!("/i/{pid}/api/printers/{id}/objects");
    let list: Value = serde_json::from_str(&phone(link, &objects)).unwrap();
    assert_eq!(
        (&list["source"], &list["can_skip"]),
        (&json!("bambu"), &json!(true))
    );
    let all = list["objects"].as_array().unwrap();
    assert!(all.len() >= 2, "{list}");
    assert_eq!(row["skip_objects"]["total"], all.len());
    for object in all {
        assert!(object["polygon"].as_array().unwrap().len() >= 3, "{object}");
        assert_eq!(object["skipped"], false);
    }
    let number = all[1]["id"].as_str().unwrap();
    let control = format!("/i/{pid}/api/printers/{id}/control");
    let form = format!("action=skip_objects&ids={number}&confirm=1");
    let told = tells(link, &control, &form);
    assert!(told["job"].is_u64(), "{told}");
    let command = probe.until("the command", || {
        (lock(&mock.seen).messages.iter())
            .find(|message| message["print"]["command"] == "skip_objects")
            .cloned()
    });
    assert_eq!(
        command["print"]["obj_list"],
        json!([number.parse::<i64>().unwrap()])
    );
    probe.until("the object left out", || {
        let list: Value = serde_json::from_str(&phone(link, &objects)).unwrap();
        (list["objects"][1]["skipped"] == true).then_some(())
    });
    session.stop_mobile_hub();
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
