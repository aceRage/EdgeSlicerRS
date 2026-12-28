//! The binding, the address and the weight, against a Spoolman server that
//! is not there (`hosts::mock`).

use std::{path::Path, time::Duration};

use super::*;
use crate::hosts::mock::{Got, Printer, Silent, U1Setup, u1};

/// A project of three plates for the U1.
const THREE_PLATES: &str = "tests/mcbrim_test.3mf";
const U1: (&str, &str) = ("Snapmaker", "Snapmaker U1");
const VORON: (&str, &str) = ("Voron", "Voron 2.4 350");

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

/// The three plates on a printer, the first of them sliced.
fn on_printer((vendor, model): (&str, &str), printer: &Printer) -> Arc<Session> {
    let session = Arc::new(Session::with_settings(None, None));
    for (name, args) in [
        (
            "set_profiles",
            json!({ "dir": reference("resources/profiles") }),
        ),
        (
            "printers_save",
            json!({ "models": [{ "vendor": vendor, "model": model }] }),
        ),
        ("project_open", json!({ "path": reference(THREE_PLATES) })),
        (
            "printer_select",
            json!({ "vendor": vendor, "model": model, "variant": "0.4" }),
        ),
        (
            "print_host_set",
            json!({ "host_type": "octoprint", "print_host": printer.address() }),
        ),
    ] {
        ask(&session, name, args);
    }
    slice(&session, 1);
    session
}

fn queue(session: &Arc<Session>, start: bool) {
    let mut args = json!({ "name": "one.gcode", "start": start, "options": { "force": true } });
    let queued = ask(session, "print_send", args.clone());
    // Paths that cross are asked about first.
    if let Some(slice) = queued["crossing"].get("slice") {
        args["crossing"] = slice.clone();
        ask(session, "print_send", args);
    }
}

/// Sends the plate; how that ended.
fn send(session: &Arc<Session>, start: bool) -> String {
    queue(session, start);
    let queue = until(session, "print_queue", |queue| queue["busy"] == false);
    let jobs = queue["jobs"].as_array().unwrap();
    jobs.last().unwrap()["said"].as_str().unwrap().to_owned()
}

/// What there is to say once nothing is under way.
fn settled(session: &Arc<Session>) -> Vec<(String, bool)> {
    for _ in 0..3000 {
        let mut taking = lock(&session.spools.0);
        if taking.pending == 0 {
            return std::mem::take(&mut taking.said);
        }
        drop(taking);
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("the weights are still under way")
}

fn set(session: &Arc<Session>, key: &str, value: &str) -> Value {
    ask(
        session,
        "preference_set",
        json!({ "key": key, "value": value }),
    )["values"]
        .clone()
}

fn bind(session: &Arc<Session>, spool: u64, slot: Value) -> Value {
    ask(
        session,
        "spoolman_bind",
        json!({ "spool": spool, "slot": slot }),
    )["bound"]
        .clone()
}

/// Spoolman switched on, spool 11 on in slot 1, 12 in slot 2 and so on.
fn with_spools(session: &Arc<Session>, address: &str) {
    set(session, ENABLED, "true");
    set(session, ADDRESS, address);
    for slot in 1..=8 {
        bind(session, 10 + slot, json!(slot));
    }
}

fn server(status: u16) -> Printer {
    Printer::start(Box::new(move |_, _| (status, "{}".into())), None)
}

/// The grams each spool was asked for.
fn taken(got: &[Got]) -> BTreeMap<String, f64> {
    got.iter()
        .map(|got| {
            assert_eq!(got.method, "PUT");
            let body: Value = serde_json::from_slice(&got.body).unwrap();
            (got.url.clone(), body["use_weight"].as_f64().unwrap())
        })
        .collect()
}

/// An OctoPrint that takes everything, `slow` with each answer.
fn octoprint(slow: Option<Duration>) -> Printer {
    Printer::start(
        Box::new(|got, _| {
            if got.url.contains("api/version") {
                (200, r#"{"api":"0.1","text":"OctoPrint 1.9"}"#.into())
            } else {
                (201, r#"{"done":true}"#.into())
            }
        }),
        slow,
    )
}

/// What the slice of the plate shown weighs.
fn weight(session: &Arc<Session>) -> f64 {
    let (done, _) = session.done(&json!({})).unwrap();
    let summary = &done.gcode.as_ref().unwrap().summary;
    costs::grams(summary, &done.sliced.settings)
}

#[test]
fn it_is_off_to_begin_with_and_asks_nobody() {
    let session = Arc::new(Session::new(None));
    let values = ask(&session, "preferences", json!({}))["values"].clone();
    assert_eq!(
        (&values[ENABLED], &values[ADDRESS], &values[DEDUCT]),
        (&json!("false"), &json!(""), &json!("true"))
    );
    let server = server(200);
    set(&session, ADDRESS, &server.address());
    assert_eq!(ask(&session, "spoolman", json!({}))["configured"], false);
    for call in ["spoolman_spools", "spoolman_deduct"] {
        assert_eq!(session.call(call, &json!({})).unwrap_err(), unset());
    }
    set(&session, ENABLED, "true");
    assert_eq!(ask(&session, "spoolman", json!({}))["configured"], true);
    assert!(server.got().is_empty());
}

#[test]
fn a_spool_is_in_one_slot_and_a_slot_has_one_spool() {
    let dir = tempfile::tempdir().unwrap();
    let open = || Arc::new(Session::with_settings(None, Some(dir.path().to_owned())));
    let session = open();
    bind(&session, 5, json!(1));
    bind(&session, 6, json!(2));
    assert_eq!(
        bind(&session, 5, json!(2)),
        json!([{ "slot": 2, "spool": 5 }])
    );
    bind(&session, 7, json!(3));
    // Kept for the next run, as the reference keeps it.
    let session = open();
    let kept = lock(&session.state).store.data.spools.clone();
    assert_eq!(kept.get("slot_1").map(String::as_str), Some("5"));
    assert_eq!(
        bind(&session, 5, Value::Null),
        json!([{ "slot": 3, "spool": 7 }])
    );
    for wrong in [
        json!({ "slot": 1 }),
        json!({ "spool": 0, "slot": 1 }),
        json!({ "spool": 1, "slot": 0 }),
    ] {
        assert!(session.call("spoolman_bind", &wrong).is_err(), "{wrong}");
    }
}

#[test]
fn a_password_in_the_address_is_kept_apart_and_never_shown() {
    let dir = tempfile::tempdir().unwrap();
    let session = Arc::new(Session::with_settings(None, Some(dir.path().to_owned())));
    let server = Printer::start(Box::new(|_, _| (200, "[]".into())), None);
    let at = server.address();
    set(&session, ENABLED, "true");
    let values = set(&session, ADDRESS, &format!("http://me:hush@{at}"));
    assert_eq!(values[ADDRESS], format!("http://{MASK}@{at}"));
    let settings = std::fs::read_to_string(dir.path().join("settings.json")).unwrap();
    assert!(settings.contains(&at) && !settings.contains("hush"));
    let sent = |session: &Arc<Session>| {
        ask(session, "spoolman_spools", json!({}));
        let got = server.got();
        got.last()
            .unwrap()
            .header("Authorization")
            .map(str::to_owned)
    };
    assert_eq!(sent(&session).as_deref(), Some("Basic bWU6aHVzaA=="));
    // Typed again as it is shown, it stays; typed without, it is forgotten.
    set(&session, ADDRESS, &format!("http://{MASK}@{at}/"));
    assert_eq!(sent(&session).as_deref(), Some("Basic bWU6aHVzaA=="));
    set(&session, ADDRESS, &at);
    assert_eq!(sent(&session), None);
    assert_eq!(lock(&session.bambu.kept).host_secret(LOGIN), Ok(None));
    // One that cannot be told from the address is not kept at all.
    let odd = json!({ "key": ADDRESS, "value": format!("http://me:hu/sh@{at}") });
    assert!(session.call("preference_set", &odd).is_err());
    let settings = std::fs::read_to_string(dir.path().join("settings.json")).unwrap();
    assert!(!settings.contains("hu/sh"));
    // The mask alone brings nothing back.
    let values = set(&session, ADDRESS, &format!("{MASK}@{at}"));
    assert_eq!(values[ADDRESS], at);
}

#[test]
fn a_print_that_was_started_takes_its_filaments_off_once() {
    let (printer, spoolman) = (octoprint(None), server(200));
    let session = on_printer(VORON, &printer);
    with_spools(&session, &spoolman.address());

    // Uploaded only: nothing is used yet.
    assert_eq!(send(&session, false), "Completed");
    assert_eq!(settled(&session), []);
    assert!(spoolman.got().is_empty());

    assert_eq!(send(&session, true), "Completed");
    let said = settled(&session);
    let [(text, false)] = said.as_slice() else {
        panic!("{said:?}")
    };
    assert!(text.starts_with("Spool Manager: deducted ") && text.contains(" g -> spool #1"));
    let got = spoolman.got();
    let sum: f64 = taken(&got).values().sum();
    assert_eq!(taken(&got).len(), got.len(), "one request for each spool");
    let whole = weight(&session);
    assert!(
        whole > 0.0 && (sum - whole).abs() < 1e-6,
        "{sum} of {whole}"
    );

    // Not with its setting off, nor from a slot without a spool.
    set(&session, DEDUCT, "false");
    assert_eq!(send(&session, true), "Completed");
    set(&session, DEDUCT, "true");
    for slot in 1..=8 {
        bind(&session, 10 + slot, Value::Null);
    }
    assert_eq!(send(&session, true), "Completed");
    assert_eq!(settled(&session), []);
    assert_eq!(spoolman.got().len(), got.len());
}

#[test]
fn it_is_the_plate_that_was_sent_and_the_spools_bound_then() {
    let (printer, spoolman) = (octoprint(Some(Duration::from_millis(300))), server(200));
    let session = on_printer(VORON, &printer);
    with_spools(&session, &spoolman.address());
    let first = weight(&session);
    queue(&session, true);
    // Meanwhile another plate is shown, not sliced, and the spools changed.
    ask(&session, "project_set", json!({ "plate": 2 }));
    for slot in 1..=8 {
        bind(&session, 90 + slot, json!(slot));
    }
    until(&session, "print_queue", |queue| queue["busy"] == false);
    settled(&session);
    let taken = taken(&spoolman.got());
    let sum: f64 = taken.values().sum();
    assert!((sum - first).abs() < 1e-6, "{sum} of {first}");
    assert!(
        taken.keys().all(|url| url.contains("/spool/1")),
        "{taken:?}"
    );
}

#[test]
fn a_print_the_printer_did_not_take_or_start_takes_nothing_off() {
    let spoolman = server(200);
    let refuses = Printer::start(Box::new(|_, _| (403, "no".into())), None);
    let session = on_printer(VORON, &refuses);
    with_spools(&session, &spoolman.address());
    assert_eq!(send(&session, true), "Error");
    assert_eq!(settled(&session), []);

    let (printer, _) = u1(U1Setup {
        refuse_start: true,
        ..U1Setup::default()
    });
    let session = on_printer(U1, &printer);
    with_spools(&session, &spoolman.address());
    assert_eq!(send(&session, true), "Error");
    assert_eq!(settled(&session), []);

    // One called off while it is sent.
    let slow = octoprint(Some(Duration::from_millis(400)));
    let session = on_printer(VORON, &slow);
    with_spools(&session, &spoolman.address());
    queue(&session, true);
    let id = ask(&session, "print_queue", json!({}))["jobs"][0]["id"].clone();
    ask(&session, "print_cancel", json!({ "id": id }));
    let queue = until(&session, "print_queue", |queue| queue["busy"] == false);
    assert_eq!(queue["jobs"][0]["state"], "canceled", "{queue}");
    assert_eq!(settled(&session), []);
    assert!(spoolman.got().is_empty());
}

#[test]
fn a_u1_that_started_the_print_takes_it_off() {
    let ((printer, _), spoolman) = (u1(U1Setup::default()), server(200));
    let session = on_printer(U1, &printer);
    with_spools(&session, &spoolman.address());
    assert_eq!(send(&session, true), "Completed");
    assert!(settled(&session).iter().all(|(_, error)| !error));
    let sum: f64 = taken(&spoolman.got()).values().sum();
    assert!((sum - weight(&session)).abs() < 1e-6);
}

#[test]
fn what_could_not_be_taken_off_is_said_and_the_send_waits_for_nothing() {
    let (printer, refuses) = (octoprint(None), server(404));
    let session = on_printer(VORON, &printer);
    with_spools(&session, &refuses.address());
    assert_eq!(send(&session, true), "Completed");
    let said = settled(&session);
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].1 && said[0].0.starts_with("Spool Manager: not deducted: "));
    assert!(said[0].0.contains("(HTTP 404)"), "{said:?}");

    // One that takes the connection and says nothing: the send is over
    // while it is still waited for, and it is asked once.
    let silent = Silent::start();
    set(&session, ADDRESS, &format!("127.0.0.1:{}", silent.port));
    assert_eq!(send(&session, true), "Completed");
    assert_eq!(ask(&session, "spoolman_said", json!({}))["pending"], true);
    let said = settled(&session);
    assert!(
        said[0].1 && said[0].0.contains("look there whether it was deducted"),
        "{said:?}"
    );
}

#[test]
fn the_last_slice_is_taken_off_by_hand() {
    let (printer, spoolman) = (octoprint(None), server(200));
    let session = on_printer(VORON, &printer);
    with_spools(&session, &spoolman.address());
    // Also with the setting for sends off, as in the reference.
    set(&session, DEDUCT, "false");
    let answer = ask(&session, "spoolman_deduct", json!({}));
    assert_eq!(answer["error"], false);
    assert!(
        answer["text"].as_str().unwrap().starts_with("Deducted: "),
        "{answer}"
    );
    let sum: f64 = taken(&spoolman.got()).values().sum();
    assert!((sum - weight(&session)).abs() < 1e-6);
    // A plate that is not sliced has nothing to take off.
    ask(&session, "project_set", json!({ "plate": 2 }));
    let none = session.call("spoolman_deduct", &json!({})).unwrap_err();
    assert!(none.starts_with("Nothing deducted."), "{none}");
}
