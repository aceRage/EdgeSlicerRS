//! What is put on a plate's list, by each way it can leave, and what
//! becomes of the list.

use std::path::Path;

use super::*;
use crate::hosts::mock::{Got, Printer, U1Setup, u1};

/// A project of three plates for the U1.
const THREE_PLATES: &str = "tests/mcbrim_test.3mf";
const U1: (&str, &str) = ("Snapmaker", "Snapmaker U1");

fn reference(path: &str) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../reference/EdgeSlicer")
        .join(path)
}

fn ask(session: &Arc<Session>, name: &str, args: Value) -> Value {
    session
        .call(name, &args)
        .unwrap_or_else(|error| panic!("{name} {args}: {error}"))
}

fn until(session: &Arc<Session>, name: &str, ready: impl Fn(&Value) -> bool) -> Value {
    for _ in 0..6000 {
        let answer = ask(session, name, json!({}));
        if ready(&answer) {
            return answer;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("{name} never came to it")
}

fn slice(session: &Arc<Session>, plate: u32) {
    ask(session, "project_set", json!({ "plate": plate }));
    ask(session, "slice", json!({}));
    let status = until(session, "status", |status| status["state"] != "slicing");
    assert_eq!(status["state"], "done", "{status}");
}

/// The three plates open, the first of them sliced.
fn opened() -> Arc<Session> {
    let session = Arc::new(Session::new(None));
    ask(
        &session,
        "project_open",
        json!({ "path": reference(THREE_PLATES) }),
    );
    slice(&session, 1);
    session
}

fn history(session: &Arc<Session>, plate: u32) -> Value {
    ask(session, "print_history", json!({ "plate": plate }))
}

/// What was done, of each entry, the newest first.
fn said(session: &Arc<Session>, plate: u32) -> Vec<String> {
    (history(session, plate)["entries"]
        .as_array()
        .unwrap()
        .iter())
    .map(|entry| entry["said"].as_str().unwrap().to_owned())
    .collect()
}

fn line(entry: &Value, label: &str) -> Option<String> {
    (entry["lines"].as_array().unwrap().iter())
        .find(|line| line[0] == label)
        .map(|line| line[1].as_str().unwrap().to_owned())
}

fn dirty(session: &Arc<Session>) -> bool {
    ask(session, "project", json!({}))["dirty"] == true
}

/// The first plate's first copy moved 5 mm along.
fn nudge(session: &Arc<Session>) {
    let (copy, world) = {
        let state = lock(&session.state);
        let project = &state.projects[state.active_index()];
        let model = &project.file.as_ref().unwrap().model;
        let id = model.plates()[0].copies()[0];
        let mut copies = model.objects().iter().flat_map(|object| object.copies());
        let copy = copies.find(|copy| copy.id() == id).unwrap();
        (id, copy.world())
    };
    let mut matrix: Vec<f64> = (world.rows.iter().enumerate())
        .flat_map(|(row, [x, y, z])| [*x, *y, *z, f64::from(u8::from(row == 3))])
        .collect();
    matrix[12] += 5.0;
    ask(
        session,
        "scene_edit",
        json!({ "op": "transform", "copies": [{ "id": copy, "matrix": matrix }] }),
    );
}

#[test]
fn files_written_are_on_the_list_by_name_alone() {
    let dir = tempfile::tempdir().unwrap();
    let session = opened();
    assert!(!dirty(&session));
    let empty = history(&session, 1);
    assert_eq!(empty["entries"], json!([]));
    assert_eq!(empty["title"], "Print history - Plate 1");

    let gcode = dir.path().join("one.gcode");
    ask(&session, "export", json!({ "path": gcode }));
    assert!(dirty(&session), "it is not in the project's file yet");
    // One that could not be written is not on it.
    let nowhere = dir.path().join("none").join("one.gcode");
    assert!(session.call("export", &json!({ "path": nowhere })).is_err());
    let list = history(&session, 1);
    let [entry] = list["entries"].as_array().unwrap().as_slice() else {
        panic!("{list}")
    };
    assert_eq!(entry["said"], "Exported to file");
    assert_eq!(entry["printer"], false);
    assert_eq!(line(entry, "File").as_deref(), Some("one.gcode"));
    assert_eq!(line(entry, "Plate").as_deref(), Some("1"));
    assert_eq!(line(entry, "Title").as_deref(), Some("mcbrim_test"));
    assert_eq!((line(entry, "Printer"), line(entry, "Model")), (None, None));
    let estimate = line(entry, "Estimate").unwrap();
    assert!(estimate.ends_with(" g"), "{estimate}");
    assert_eq!(entry["time"].as_str().unwrap().len(), 16);
    // An export is no send.
    assert_eq!(list["changed"], Value::Null);
    let plates = ask(&session, "project", json!({}))["plates"].clone();
    assert_eq!(plates[0]["was_sent"], false);

    // Every plate of a sliced file, and none that is not in it.
    slice(&session, 2);
    let path = dir.path().join("all.gcode.3mf");
    ask(
        &session,
        "export_sliced",
        json!({ "path": path, "all": true }),
    );
    assert_eq!(said(&session, 1).len(), 2);
    assert_eq!(said(&session, 2), ["Exported to file"]);
    assert_eq!(said(&session, 3), [""; 0]);
    // Written over the same file only once it was asked.
    let again = ask(&session, "export_sliced", json!({ "path": path }));
    assert_eq!(again["exists"], true);
    assert_eq!(said(&session, 2).len(), 1);
}

#[test]
fn a_list_goes_with_its_plate_through_undo_and_files() {
    let dir = tempfile::tempdir().unwrap();
    let session = opened();
    ask(
        &session,
        "export",
        json!({ "path": dir.path().join("one.gcode") }),
    );
    // Moved, duplicated, taken away and brought back.
    ask(
        &session,
        "scene_edit",
        json!({ "op": "plate_duplicate", "plate": 1 }),
    );
    assert_eq!(said(&session, 4), [""; 0]);
    ask(&session, "undo", json!({}));
    assert_eq!(said(&session, 1).len(), 1, "undo takes no entry away");
    ask(
        &session,
        "scene_edit",
        json!({ "op": "plate_front", "plate": 2 }),
    );
    assert_eq!((said(&session, 1).len(), said(&session, 2).len()), (0, 1));
    ask(
        &session,
        "scene_edit",
        json!({ "op": "delete_plate", "plate": 2 }),
    );
    assert_eq!((said(&session, 1).len(), said(&session, 2).len()), (0, 0));
    ask(&session, "undo", json!({}));
    assert_eq!(said(&session, 2).len(), 1);
    ask(&session, "undo", json!({}));

    // Saved as another file it goes along, and nothing is unsaved then.
    let saved = dir.path().join("saved.3mf");
    ask(&session, "project_save", json!({ "path": saved }));
    assert!(!dirty(&session));
    let before = history(&session, 1);
    let other = Arc::new(Session::new(None));
    ask(&other, "project_open", json!({ "path": saved }));
    assert_eq!(history(&other, 1)["entries"], before["entries"]);
    assert!(!dirty(&other));
    // A sliced file of it is handed on without it.
    slice(&other, 1);
    let sliced = dir.path().join("sliced.gcode.3mf");
    ask(&other, "export_sliced", json!({ "path": sliced }));
    let text_of = |path: &Path| {
        let mut archive = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
        let mut entry = archive.by_name("Metadata/model_settings.config").unwrap();
        let mut text = String::new();
        std::io::Read::read_to_string(&mut entry, &mut text).unwrap();
        text
    };
    let holds = |path: &Path| text_of(path).matches(edge_engine::PRINT_HISTORY).count();
    // Its keys in the order the reference writes them, here too.
    let start = concat!(
        r#"<metadata key="edgeslicer_print_history" value="{&quot;entries&quot;:[{"#,
        r#"&quot;action&quot;:&quot;exported&quot;,&quot;conn&quot;:&quot;file&quot;,"#,
        r#"&quot;est_s&quot;:"#
    );
    assert!(text_of(&saved).contains(start), "{}", text_of(&saved));
    assert_eq!((holds(&saved), holds(&sliced)), (1, 0));

    // Cleared, it is so in the file once it is saved, and undo is no way
    // back.
    let cleared = ask(&other, "print_history_clear", json!({ "plate": 1 }));
    assert_eq!(cleared["entries"], json!([]));
    assert!(dirty(&other));
    ask(&other, "project_save", json!({}));
    assert_eq!(holds(&saved), 0);
}

/// The project open and on the U1 at `printer`, or on an OctoPrint's.
fn on_printer(vendor_model: (&str, &str), printer: &Printer, key: Option<&str>) -> Arc<Session> {
    kept_on_printer(vendor_model, printer, key, None)
}

fn kept_on_printer(
    vendor_model: (&str, &str),
    printer: &Printer,
    key: Option<&str>,
    data: Option<&Path>,
) -> Arc<Session> {
    let session = Arc::new(Session::with_settings(None, data.map(Path::to_owned)));
    ask(
        &session,
        "set_profiles",
        json!({ "dir": reference("resources/profiles") }),
    );
    let (vendor, model) = vendor_model;
    ask(
        &session,
        "printers_save",
        json!({ "models": [{ "vendor": vendor, "model": model }] }),
    );
    ask(
        &session,
        "project_open",
        json!({ "path": reference(THREE_PLATES) }),
    );
    ask(
        &session,
        "printer_select",
        json!({ "vendor": vendor, "model": model, "variant": "0.4" }),
    );
    ask(
        &session,
        "print_host_set",
        json!({ "host_type": "octoprint", "print_host": printer.address(), "apikey": key }),
    );
    slice(&session, 1);
    session
}

fn send(session: &Arc<Session>, name: &str, start: bool) -> Value {
    let mut args = json!({ "name": name, "start": start, "options": { "force": true } });
    let mut queued = ask(session, "print_send", args.clone());
    // Paths that cross are asked about first.
    if let Some(slice) = queued["crossing"].get("slice") {
        args["crossing"] = slice.clone();
        queued = ask(session, "print_send", args);
    }
    assert!(queued["id"].is_number(), "{queued}");
    until(session, "print_queue", |queue| queue["busy"] == false)
}

#[test]
fn a_u1s_sends_are_on_the_list_and_a_changed_plate_is_said() {
    let (printer, _) = u1(U1Setup::default());
    let session = on_printer(U1, &printer, None);
    send(&session, "one.gcode", false);
    assert_eq!(said(&session, 1), ["Uploaded only"]);
    let list = history(&session, 1);
    let entry = &list["entries"][0];
    assert_eq!(
        line(entry, "Connection").as_deref(),
        Some("Snapmaker LAN"),
        "{list}"
    );
    assert_eq!(line(entry, "Model").as_deref(), Some("Snapmaker U1"));
    assert!(!list.to_string().contains("127.0.0.1"), "{list}");
    assert_eq!(list["changed"], Value::Null);
    let plates = ask(&session, "project", json!({}))["plates"].clone();
    assert_eq!(plates[0]["was_sent"], true);
    assert_eq!(plates[1]["was_sent"], false);

    nudge(&session);
    assert_eq!(
        history(&session, 1)["changed"],
        "This plate was changed after it was last sent to a printer."
    );
    ask(&session, "undo", json!({}));
    assert_eq!(history(&session, 1)["changed"], Value::Null);
    slice(&session, 1);
    let queue = send(&session, "two.gcode", true);
    assert_eq!(queue["jobs"][1]["said"], "Completed", "{queue}");
    assert_eq!(said(&session, 1), ["Sent and started", "Uploaded only"]);
}

#[test]
fn a_file_the_u1_has_but_did_not_start_was_uploaded_only() {
    let (printer, _) = u1(U1Setup {
        refuse_start: true,
        ..U1Setup::default()
    });
    let session = on_printer(U1, &printer, None);
    let queue = send(&session, "one.gcode", true);
    assert_eq!(queue["jobs"][0]["said"], "Error", "{queue}");
    assert_eq!(said(&session, 1), ["Uploaded only"]);
}

#[test]
fn a_send_that_fails_is_not_on_the_list() {
    let printer = Printer::start(
        Box::new(|got: &Got, _: &[Got]| match got.header("X-Api-Key") {
            Some("right") if got.url.contains("api/version") => {
                (200, r#"{"api":"0.1","text":"OctoPrint 1.9"}"#.into())
            }
            Some("right") => (201, r#"{"done":true}"#.into()),
            _ => (403, "Invalid API key".into()),
        }),
        None,
    );
    let wrong = on_printer(("Voron", "Voron 2.4 350"), &printer, Some("wrong"));
    let queue = send(&wrong, "one.gcode", false);
    assert_eq!(queue["jobs"][0]["said"], "Error", "{queue}");
    assert_eq!(said(&wrong, 1), [""; 0]);
    assert!(!history(&wrong, 1).to_string().contains("OctoPrint"));

    let session = on_printer(("Voron", "Voron 2.4 350"), &printer, Some("right"));
    let queue = send(&session, "one.gcode", true);
    assert_eq!(queue["jobs"][0]["said"], "Completed", "{queue}");
    assert_eq!(said(&session, 1), ["Sent and started"]);
    let list = history(&session, 1);
    assert_eq!(
        line(&list["entries"][0], "Connection").as_deref(),
        Some("OctoPrint")
    );
}

#[test]
fn an_entry_goes_to_the_plate_that_left_wherever_it_is_by_then() {
    let session = opened();
    let (args, way) = (json!({}), Way::file(Path::new("one.gcode")));
    let (done, plate) = session.done(&args).unwrap();
    let sending = session.sending(&args, &[(plate, done)], &way).unwrap();
    ask(
        &session,
        "scene_edit",
        json!({ "op": "plate_front", "plate": 2 }),
    );
    session.sent(sending, None);
    assert_eq!((said(&session, 1).len(), said(&session, 2).len()), (0, 1));
    // As it was called when it left.
    let entry = &history(&session, 2)["entries"][0];
    assert_eq!(line(entry, "Plate").as_deref(), Some("1"));
}

#[test]
fn an_address_is_no_printers_name() {
    for name in [
        "192.168.1.5",
        "U1 (192.168.1.5:7125)",
        "http://u1/",
        "u1.local",
        "[fe80::1]:7125",
        "left.tail1234.ts.net",
        "octopi:5000",
        "",
    ] {
        assert_eq!(name_of(name, "Snapmaker U1"), "Snapmaker U1", "{name}");
    }
    for name in ["Workshop", "HD2-X", "Voron 2.4 250", "Left: bay", "Mk4.5"] {
        assert_eq!(name_of(name, "Snapmaker U1"), name);
    }
}

#[test]
fn times_and_ways_read_as_the_references() {
    assert_eq!(utc(1_791_208_802), "2026-10-05T14:00:02Z");
    assert_eq!(uid().len(), 12);
    assert!(offset_at(1_791_208_802).abs() <= 14 * 60);
    for (seconds, text) in [
        (0, ""),
        (30, "30 s"),
        (2_730, "45 min"),
        (4_980, "1 h 23 min"),
    ] {
        assert_eq!(duration_said(seconds), text);
    }
    assert_eq!(connection_said("moonraker"), "Moonraker");
    assert_eq!(connection_said("creality_print"), "Creality print");
    assert_eq!(connection_said("multiace"), "multiACE");
}

/// The list of every project's sends, by the ways of a print host: one entry
/// for each that went, a copy of what went when that is wanted, and nothing
/// of where the printer is.
#[test]
fn a_send_to_a_host_is_on_the_list_of_all_sends() {
    let data = tempfile::tempdir().unwrap();
    let (printer, _) = u1(U1Setup::default());
    let session = kept_on_printer(U1, &printer, None, Some(data.path()));
    send(&session, "one.gcode", false);
    let sends = session.sends();
    let [(entry, None)] = &sends[..] else {
        panic!("{sends:?}")
    };
    assert_eq!(entry.project, "mcbrim_test");
    assert!(entry.path.as_ref().unwrap().ends_with("mcbrim_test.3mf"));
    assert_eq!(
        (&entry.plates[..], entry.action.as_str()),
        (&[1][..], "uploaded")
    );
    assert_eq!(entry.connection, "snapmaker_lan");
    assert_eq!(entry.model, "Snapmaker U1");
    assert_eq!(entry.file, "one.gcode");
    assert!(entry.seconds > 0 && entry.grams > 0.0, "{entry:?}");
    let grams: f64 = entry.filaments.iter().map(|film| film.grams).sum();
    assert!((grams - entry.grams).abs() < 1e-6, "{entry:?}");
    assert!(entry.filaments[0].colour.starts_with('#'), "{entry:?}");

    // With copies on, what the printer was given. An export is no send.
    session.keeps_copies();
    let path = data.path().join("exported.gcode");
    let mut args = json!({ "path": path });
    let written = ask(&session, "export", args.clone());
    if let Some(slice) = written["crossing"].get("slice") {
        args["crossing"] = slice.clone();
        ask(&session, "export", args);
    }
    send(&session, "two.gcode", true);
    let sends = session.sends();
    assert_eq!(sends.len(), 2);
    assert_eq!(sends[1].0.action, "sent_started");
    let copy = sends[1].1.as_ref().unwrap();
    assert!(copy.starts_with(b"; "), "{:?}", &copy[..20]);
    assert_eq!(copy.len() as u64, sends[1].0.kept.as_ref().unwrap().bytes);
    assert_eq!(
        said(&session, 1).len(),
        3,
        "the plate's own list has the export"
    );
    let list = std::fs::read_to_string(data.path().join("sent").join("list.jsonl")).unwrap();
    assert!(!list.contains("127.0.0.1"), "{list}");

    // A project closed while it was sent: its plates have no list any more.
    let (plate, done) = {
        let state = lock(&session.state);
        let project = &state.projects[state.active_index()];
        (
            project.plate,
            project.results[&crate::api::slot(project.plate)].clone(),
        )
    };
    let way = Way {
        action: PrintAction::UploadedOnly,
        connection: "octoprint",
        printer: "Bench printer".into(),
        file: "late.gcode".into(),
    };
    let leaving = session.sending(&json!({}), &[(plate, done)], &way).unwrap();
    let id = ask(&session, "projects", json!({}))["active"].clone();
    ask(
        &session,
        "project_close",
        json!({ "id": id, "discard": true }),
    );
    session.sent(leaving, None);
    assert_eq!(session.sends()[2].0.printer, "Bench printer");
}

#[test]
fn a_failed_send_is_on_no_list() {
    let data = tempfile::tempdir().unwrap();
    let printer = Printer::start(
        Box::new(|got: &Got, _: &[Got]| match got.header("X-Api-Key") {
            Some("right-key") if got.url.contains("api/version") => {
                (200, r#"{"api":"0.1","text":"OctoPrint 1.9"}"#.into())
            }
            Some("right-key") => (201, r#"{"done":true}"#.into()),
            _ => (403, "Invalid API key".into()),
        }),
        None,
    );
    let voron = ("Voron", "Voron 2.4 350");
    let session = kept_on_printer(voron, &printer, Some("wrong"), Some(data.path()));
    session.keeps_copies();
    send(&session, "one.gcode", false);
    assert_eq!(session.sends(), []);
    assert!(!data.path().join("gcode_archive").exists());

    let data = tempfile::tempdir().unwrap();
    let session = kept_on_printer(voron, &printer, Some("right-key"), Some(data.path()));
    send(&session, "one.gcode", true);
    let sends = session.sends();
    assert_eq!(sends.len(), 1);
    assert_eq!(sends[0].0.connection, "octoprint");
    let list = std::fs::read_to_string(data.path().join("sent").join("list.jsonl")).unwrap();
    assert!(
        !list.contains("right-key") && !list.contains("127.0.0.1"),
        "{list}"
    );
}

#[test]
fn a_printer_goes_by_no_serial_host_or_key() {
    let named = |name: &str| {
        plain_name(
            name,
            "http://u1-shop/",
            &["01P00A123456789", "12345678", ""],
        )
    };
    assert_eq!(named("Workshop"), "Workshop");
    assert_eq!(named("My U1-Shop printer"), "My U1-Shop printer");
    assert_eq!(named("U1-shop"), "");
    assert_eq!(named("P1S 01p00a123456789"), "");
    assert_eq!(named("P1S (12345678)"), "");
    assert_eq!(name_of("pi@bench.local", "Voron 2.4 350"), "Voron 2.4 350");
}

/// multiACE's inbox, and a Centauri Carbon.
#[test]
fn an_inbox_and_an_elegoo_are_on_the_list_of_all_sends() {
    let data = tempfile::tempdir().unwrap();
    let printer = Printer::start(
        Box::new(
            |got: &Got, _: &[Got]| match (got.method.as_str(), got.url.as_str()) {
                ("GET", "/") => (200, "<html><title>ELEGOO</title></html>".into()),
                ("POST", "/uploadFile/upload") => (
                    200,
                    json!({ "code": "000000", "success": true }).to_string(),
                ),
                ("POST", _) => (200, json!({ "ok": true }).to_string()),
                ("GET", url) if url.contains("inbox") => (200, json!({ "ok": true }).to_string()),
                _ => (404, "Not Found".into()),
            },
        ),
        None,
    );
    let session = kept_on_printer(U1, &printer, None, Some(data.path()));
    session.keeps_copies();
    let out = |more: Value| {
        let mut args = json!({ "name": "one.gcode", "start": false });
        args.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        let mut queued = ask(&session, "print_send", args.clone());
        if let Some(slice) = queued["crossing"].get("slice") {
            args["crossing"] = slice.clone();
            queued = ask(&session, "print_send", args);
        }
        assert!(queued["id"].is_number(), "{queued}");
        until(&session, "print_queue", |queue| queue["busy"] == false)
    };
    let queue = out(json!({ "multiace": printer.address() }));
    assert_eq!(queue["jobs"][0]["said"], "Completed", "{queue}");
    ask(
        &session,
        "print_host_set",
        json!({ "host_type": "elegoolink", "print_host": printer.address() }),
    );
    let queue = out(json!({}));
    assert_eq!(queue["jobs"][1]["said"], "Completed", "{queue}");
    let sends = session.sends();
    let told: Vec<(&str, &str)> = (sends.iter())
        .map(|(entry, _)| (entry.connection.as_str(), entry.action.as_str()))
        .collect();
    assert_eq!(told, [("multiace", "uploaded"), ("elegoolink", "uploaded")]);
    assert_eq!(sends[0].0.printer, "multiACE");
    assert!(sends.iter().all(|(_, copy)| copy.is_some()));
    assert!(!format!("{sends:?}").contains("127.0.0.1"));
}
