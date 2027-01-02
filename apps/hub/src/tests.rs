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
    // A test's hub has no push service to reach.
    assert_eq!(
        (&state["push"]["on"], &state["push"]["available"]),
        (&json!(true), &json!(false))
    );
    let state = ask(folder, "notify", &json!({ "on": false })).unwrap();
    assert_eq!(state["push"]["on"], false);
    assert!(ask(folder, "decide", &json!({ "id": "x", "allow": true })).is_err());
    assert!(ask(folder, "nothing", &json!({})).is_err());
    // Remote access is off; a test finds no Tailscale, and says so.
    assert_eq!(state["remote"]["state"], "off");
    let remote = |word: &str| {
        let folder = folder.display().to_string();
        crate::commands::run(&["remote", word, "--folder", &folder].map(str::to_owned))
    };
    remote("off").unwrap();
    assert!(remote("on").unwrap_err().contains("Install it on both"));
    assert!(remote("maybe").is_err());
    let state = ask(folder, "state", &json!({})).unwrap();
    assert_eq!(state["remote"]["on"], false);
    assert_eq!(hub.close(), None);
    // One that ended without a word may have left its address behind.
    let status = || {
        let folder = folder.display().to_string();
        crate::commands::run(&["status", "--folder", &folder].map(str::to_owned)).unwrap_err()
    };
    assert!(!status().contains("tailnet"));
    let kept = json!({ "on": true, "login": "a", "name": "a.b", "port": 4100 });
    std::fs::write(folder.join("remote.json"), kept.to_string()).unwrap();
    assert!(status().contains("tailscale serve --https=443 off"));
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
    let id = put(folder, "Shed", address, "octoprint", "", Some("s3cret"), "").unwrap();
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
        "",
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

/// A Flashforge printer is asked with its serial number and its check code,
/// and the phones are told neither.
#[test]
fn a_flashforge_printer_is_shown_to_the_phones() {
    use edge_devices::hosts::flashforge_mock::{CODE, SERIAL, creator_5_pro, flashforge};
    let folder = tempfile::tempdir().unwrap();
    let folder = folder.path();
    let (printer, _state) = flashforge(creator_5_pro());
    let hub = open(folder, Ports::Any, Reach::Here, false).unwrap();
    let address = printer.address();
    put(
        folder,
        "Studio",
        &address,
        "flashforge",
        "",
        Some(CODE),
        SERIAL,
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
    assert_eq!(rows[0]["online"], true, "{rows}");
    let told = rows.to_string();
    assert!(!told.contains(CODE) && !told.contains(SERIAL), "{told}");
}

/// A Creality K3 needs no key; its readings come by its WebSocket.
#[test]
fn a_creality_printer_is_shown_to_the_phones() {
    use edge_devices::hosts::{creality, creality_mock};
    use std::sync::atomic::Ordering;
    let _only = creality::TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let (mock, _state) = creality_mock::creality(creality_mock::printing(creality_mock::k3()));
    creality::TEST_PORT.store(mock.socket_port, Ordering::SeqCst);
    let folder = tempfile::tempdir().unwrap();
    let folder = folder.path();
    let hub = open(folder, Ports::Any, Reach::Here, false).unwrap();
    let address = mock.http.address();
    put(folder, "Loft", &address, "crealityprint", "", None, "").unwrap();
    let mut rows = Value::Null;
    for _ in 0..200 {
        rows = json!(hub.printers(std::time::Duration::from_millis(100)));
        if rows[0]["online"] == true {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    creality::TEST_PORT.store(0, Ordering::SeqCst);
    assert_eq!(rows[0]["online"], true, "{rows}");
    assert!(rows.to_string().contains("Gear.gcode"), "{rows}");
}

/// It stays small enough for a Raspberry Pi: no slicing engine, no window
/// and no async runtime comes in with one of its dependencies.
#[test]
fn nothing_heavy_comes_with_it() {
    let lock = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Cargo.lock");
    let lock = std::fs::read_to_string(lock).unwrap();
    // Each package's name and what it needs, by name.
    let packages: Vec<(&str, Vec<&str>)> = (lock.split("[[package]]").skip(1))
        .map(|package| {
            let quoted = |line: &'static str| {
                (package.lines().find_map(|l| l.strip_prefix(line))).map(|l| l.trim_matches('"'))
            };
            let needs = (package.lines())
                .filter_map(|l| l.strip_prefix(" \""))
                .map(|l| l.split([' ', '"']).next().unwrap_or_default());
            (quoted("name = ").unwrap(), needs.collect())
        })
        .collect();
    let mut comes = vec!["edge-hub-program"];
    let mut at = 0;
    while let Some(name) = comes.get(at).copied() {
        for (_, needs) in packages.iter().filter(|(package, _)| *package == name) {
            for need in needs {
                if !comes.contains(need) {
                    comes.push(need);
                }
            }
        }
        at += 1;
    }
    assert!(comes.contains(&"ring"), "the file was read");
    let own: Vec<&&str> = comes.iter().filter(|n| n.starts_with("edge-")).collect();
    for name in &own {
        let known = [
            "edge-hub-program",
            "edge-hub",
            "edge-devices",
            "edge-config",
        ];
        assert!(known.contains(name), "{name}");
    }
    for heavy in ["tauri", "tokio", "hyper", "reqwest", "wgpu", "openssl-sys"] {
        assert!(!comes.contains(&heavy), "{heavy}");
    }
}
