//! "Send" and "Send all" against the mock bridge.

use serde_json::{Value, json};

use super::clean_name;
use crate::api::bambu_lan::tests::{CODE, Probe};
use crate::ultranet::mock::{Mock, Setup};

const P1S: &str = "Bambu Lab P1S 0.4 nozzle";

/// A printer connected and the small project sliced for it.
fn ready(mock: &Mock, machine: &str) -> (Probe, u64) {
    let probe = Probe::new(Some(mock));
    probe.add_printer(CODE);
    probe.connected();
    let project = probe.sliced_for(machine, "Bambu PLA Basic");
    (probe, project)
}

fn dev_id(probe: &Probe) -> Value {
    probe.ask("bambu_printers", json!({}))["selected"].clone()
}

fn store(probe: &Probe, project: u64, all: bool, name: &str) -> Value {
    let answer = probe.ask(
        "bambu_store",
        json!({ "project": project, "all": all, "dev_id": dev_id(probe), "name": name }),
    );
    probe.task_end(answer["task"].as_u64().unwrap())
}

#[test]
fn a_sliced_file_is_put_on_the_card_and_nothing_is_started() {
    let mock = Mock::new(Setup::default());
    let (probe, project) = ready(&mock, P1S);
    let dialog = probe.ask("bambu_store_prepare", json!({ "project": project }));
    assert_eq!(dialog["status"]["key"], "ready", "{dialog}");
    assert_eq!(dialog["status"]["can_send"], true);
    assert_eq!(dialog["printer"], dev_id(&probe));
    assert!(dialog["name"].as_str().unwrap().starts_with("twopart"));

    probe.session.keeps_copies();
    let end = store(&probe, project, false, "bracket: v2");
    assert_eq!(end["ok"], true, "{end}");
    assert_eq!(
        end["message"],
        "Successfully sent. Close current page in 3 s"
    );
    let sent = mock.requests("start_send_gcode_to_sdcard");
    assert_eq!(sent.len(), 1, "the file alone, no check before it");
    let params = &sent[0]["params"];
    assert_eq!(params["project_name"], "bracket v2.gcode.3mf");
    assert_eq!(params["plate_index"], 1);
    let written = std::path::Path::new(params["filename"].as_str().unwrap());
    assert!(!written.exists(), "the file sent is not left behind");
    assert!(mock.requests("start_local_print").is_empty());
    assert!(mock.requests("start_sdcard_print").is_empty());

    let history = probe.ask("print_history", json!({ "project": project }));
    assert_eq!(history["entries"].as_array().unwrap().len(), 1, "{history}");
    assert!(history.to_string().contains("Uploaded only"), "{history}");
    let sends = probe.session.sends();
    assert_eq!(sends.len(), 1);
    assert_eq!(sends[0].0.action, "uploaded");
    assert!(sends[0].1.as_ref().unwrap().starts_with(b"PK"));

    // Every plate: no plate's number.
    let end = store(&probe, project, true, "every plate");
    assert_eq!(end["ok"], true, "{end}");
    let sent = mock.requests("start_send_gcode_to_sdcard");
    assert_eq!(sent[1]["params"]["plate_index"], 0);
    probe.never_said_a_code();
}

#[test]
fn what_the_printer_cannot_take_is_said_first() {
    let mock = Mock::new(Setup {
        sdcard: false,
        ..Setup::default()
    });
    let (probe, project) = ready(&mock, P1S);
    let args = json!({ "project": project, "dev_id": dev_id(&probe), "name": "part" });
    let status = |probe: &Probe| {
        probe.ask("bambu_store_prepare", json!({ "project": project }))["status"].clone()
    };
    let why = "A MicroSD card needs to be inserted before sending to the printer SD card.";
    assert_eq!(status(&probe)["message"], why);
    assert_eq!(
        probe.session.call("bambu_store", &args).unwrap_err(),
        why,
        "nor when it is asked for all the same"
    );

    let mock = Mock::new(Setup::default());
    let (probe, project) = ready(&mock, "Bambu Lab H2D 0.4 nozzle");
    let status = probe.ask("bambu_store_prepare", json!({ "project": project }))["status"].clone();
    assert_eq!(status["key"], "unsupported_printer", "{status}");
    assert_eq!(status["can_send"], false);
    assert!(mock.requests("start_send_gcode_to_sdcard").is_empty());
}

#[test]
fn a_printer_that_prints_is_given_the_file_all_the_same() {
    let mock = Mock::new(Setup {
        state: "RUNNING".into(),
        ..Setup::default()
    });
    let (probe, project) = ready(&mock, P1S);
    assert_eq!(store(&probe, project, false, "next")["ok"], true);
}

#[test]
fn a_file_that_does_not_arrive_says_why() {
    let mock = Mock::new(Setup {
        upload_fails: Some(("", "upload")),
        ..Setup::default()
    });
    let (probe, project) = ready(&mock, P1S);
    let end = store(&probe, project, false, "part");
    assert_eq!(end["ok"], false);
    assert_eq!(
        end["error"],
        "Printer storage unavailable: insert a USB drive or check free space."
    );
    assert!(end["detail"].as_str().unwrap().contains("550"), "{end}");

    mock.setup.lock().unwrap().upload_fails = Some(("", "unreachable"));
    let end = store(&probe, project, false, "part");
    assert_eq!(
        end["error"],
        "LAN send failed: could not connect to the printer (error -5010)."
    );
    assert!(!end.to_string().contains("cloud"), "{end}");

    let mut setup = mock.setup.lock().unwrap();
    (setup.upload_fails, setup.ftp_code) = (None, Some("87654321".into()));
    drop(setup);
    let end = store(&probe, project, false, "part");
    assert_eq!(end["refused"], true, "{end}");
    let history = probe.ask("print_history", json!({ "project": project }));
    assert_eq!(history["entries"], json!([]));
    assert_eq!(probe.session.sends(), []);
    probe.never_said_a_code();
}

#[test]
fn a_name_is_made_one_the_printer_takes() {
    assert_eq!(clean_name("two  parts").unwrap(), "two parts");
    assert_eq!(clean_name("a_?_b/c.").unwrap(), "a_bc");
    assert_eq!(clean_name("../..").unwrap(), "plate_1");
    assert_eq!(clean_name("gear__1").unwrap(), "gear__1");
    assert_eq!(
        clean_name("").unwrap_err(),
        "The name field is not allowed to be empty."
    );
    assert_eq!(
        clean_name(" gear").unwrap_err(),
        "The name is not allowed to start with a space."
    );
    assert_eq!(
        clean_name("gear ").unwrap_err(),
        "The name is not allowed to end with a space."
    );
}
