//! The program as it is used, on 127.0.0.1 with a mock printer: its hub is
//! opened as `run` opens it, but on a port the system picks.

use edge_devices::hosts::mock;
use edge_hub::{Ports, Reach};
use serde_json::{Value, json};

use crate::commands::{ask, open, put, remove};

#[test]
fn the_commands_reach_the_hub_that_runs() {
    let folder = tempfile::tempdir().unwrap();
    let folder = folder.path();
    assert!(
        ask(folder, "state", &json!({}))
            .unwrap_err()
            .contains("not running")
    );
    let hub = open(folder, Ports::Any, Reach::Here, false).unwrap();
    let state = ask(folder, "state", &json!({})).unwrap();
    assert_eq!(
        (&state["open"], &state["port"]),
        (&json!(true), &json!(hub.port()))
    );
    let link = state["link"].as_str().unwrap().to_owned();
    let state = ask(folder, "new_link", &json!({ "forget": true })).unwrap();
    assert_ne!(state["link"], json!(link));
    assert!(ask(folder, "decide", &json!({ "id": "x", "allow": true })).is_err());
    assert!(ask(folder, "nothing", &json!({})).is_err());
    drop(hub);
    assert!(
        ask(folder, "state", &json!({}))
            .unwrap_err()
            .contains("not running")
    );
}

/// The folder is its owner's alone, and what is secret is in one file.
#[test]
fn a_printers_key_is_in_the_secrets_file_alone() {
    let above = tempfile::tempdir().unwrap();
    let folder = &above.path().join("made").join("edge-hub");
    let address = "http://me:word@127.0.0.1:1";
    let id = put(folder, "Shed", address, "octoprint", "", Some("s3cret")).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |path: &std::path::Path| std::fs::metadata(path).unwrap().permissions().mode();
        assert_eq!(mode(folder) & 0o077, 0);
        assert_eq!(mode(&folder.join(edge_devices::secrets::FILE)) & 0o077, 0);
    }
    let holds = |secret: &str| {
        (std::fs::read_dir(folder).unwrap())
            .map(|entry| entry.unwrap().path())
            .filter(|path| std::fs::read_to_string(path).unwrap().contains(secret))
            .count()
    };
    assert_eq!((holds("s3cret"), holds("word"), holds("Shed")), (1, 1, 1));
    remove(folder, &id).unwrap();
    assert_eq!((holds("s3cret"), holds("word"), holds("Shed")), (0, 0, 0));
    assert!(remove(folder, &id).is_err());
}

#[test]
fn a_printer_added_while_it_runs_is_shown_to_the_phones() {
    let folder = tempfile::tempdir().unwrap();
    let folder = folder.path();
    let (printer, _state) = mock::octoprint("k3y");
    let hub = open(folder, Ports::Any, Reach::Here, false).unwrap();
    put(
        folder,
        "Shed",
        &printer.address(),
        "octoprint",
        "",
        Some("k3y"),
    )
    .unwrap();
    let mut rows = Value::Null;
    for _ in 0..200 {
        rows = json!(hub.printers(std::time::Duration::from_millis(100)));
        if rows[0]["online"] == true {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert_eq!(
        (&rows[0]["name"], &rows[0]["online"]),
        (&json!("Shed"), &json!(true)),
        "{rows}"
    );
    assert!(!rows.to_string().contains("k3y"));
}
