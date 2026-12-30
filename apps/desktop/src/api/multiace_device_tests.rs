//! Device's multiACE card through the session, against a printer that is a
//! mock on 127.0.0.1.

use std::sync::Arc;

use serde_json::{Value, json};

use super::super::Session;
use crate::hosts::mock::Printer;
use crate::hosts::multiace::loadout::tests::{DEVICE_LIVE, DEVICE_STATE, printer};

fn session(machine: &str) -> Arc<Session> {
    let session = Arc::new(Session::new(None));
    let ask = |name: &str, args: Value| {
        (session.call(name, &args)).unwrap_or_else(|error| panic!("{name} {args}: {error}"))
    };
    ask("project_new", json!({}));
    let presets = ask(
        "presets",
        json!({ "vendor": "Snapmaker", "machine": machine }),
    );
    ask(
        "project_set",
        json!({
            "source": "presets", "vendor": "Snapmaker", "machine": machine,
            "process": presets["processes"][0], "filaments": [presets["filaments"][0]],
            "initial": true,
        }),
    );
    session
}

fn look(printer: &Printer) -> Value {
    let session = session("Snapmaker U1 (0.4 nozzle) multiACE");
    let args = json!({ "address": printer.address() });
    session.call("multiace_device", &args).unwrap()
}

#[test]
fn the_card_says_what_each_unit_and_head_has() {
    let printer = printer(&[
        ("multiace/api/version", 200, r#"{"version": "1.97"}"#),
        ("multiace/api/preflight/livedata", 200, DEVICE_LIVE),
        ("multiace/api/state", 200, DEVICE_STATE),
        (
            "multiace/api/preflight/inbox",
            200,
            r#"{"pending": true, "name": "benchy.gcode"}"#,
        ),
    ]);
    let told = look(&printer);
    assert_eq!(
        told["title"],
        "multiACE 1.97 · multi mode (slot N of every unit feeds head N)"
    );
    assert_eq!(
        (&told["notes"], &told["waiting"]),
        (&Value::Null, &json!(true))
    );
    assert!(told["inbox"].as_str().unwrap().contains(": benchy.gcode."));
    let origin = told["page"].as_str().unwrap().strip_suffix("/multiace/");
    assert!(origin.is_some_and(|origin| origin.starts_with("http://127.0.0.1:")));

    let heads = told["heads"].as_array().unwrap();
    let of = |key: &str| {
        heads
            .iter()
            .map(|head| head[key].clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(of("name"), ["Head 1", "Head 2", "Head 3", "Head 4"]);
    assert_eq!(
        of("feed"),
        [
            "slot 1 of any unit",
            "slot 2 of any unit",
            "fed by hand",
            "slot 4 of any unit"
        ]
    );
    // What did not get through to a head is not in it.
    assert_eq!(
        of("holds"),
        [
            "holds unit 1 slot 1",
            "",
            "",
            "loading unit 2 slot 4 failed"
        ]
    );
    assert_eq!(of("material"), ["PLA", "", "TPU", ""]);
    assert_eq!(of("failed"), [false, false, false, true]);
    assert_eq!(heads[3]["nozzle"], 0.6);

    let units = told["units"].as_array().unwrap();
    assert_eq!(units.len(), 2);
    assert_eq!(units[0]["name"], "Unit 1 (Left shelf)");
    assert_eq!(
        units[0]["said"],
        "connected · humidity 32% · 41 °C · dryer drying"
    );
    assert_eq!(units[1]["said"], "connected");
    let slots = &units[0]["slots"];
    assert_eq!(
        slots[0]["detail"],
        "Anycubic · RFID tag · ready · #ff8800\nUnit 1 slot 1 = tool T4 in the multiACE profile"
    );
    assert_eq!([&slots[1]["empty"], &slots[2]["hint"]], [true, true]);
    assert!(slots[2]["detail"].as_str().unwrap().contains("not checked"));
    assert_eq!([&slots[3]["loaded"], &slots[3]["empty"]], [false, false]);
    assert!(
        slots[3]["detail"]
            .as_str()
            .unwrap()
            .starts_with("nothing reported · loading\n")
    );
    // Nothing is sent but questions.
    assert!(printer.got().iter().all(|got| got.method == "GET"));
}

#[test]
fn a_unit_that_is_off_measures_nothing() {
    let printer = printer(&[
        (
            "multiace/api/preflight/livedata",
            200,
            r#"{"live_slots": [], "head_ctx": {"mode": "multi", "connected_aces": []}}"#,
        ),
        (
            "multiace/api/state",
            200,
            r#"{"aces": [{"idx": 0, "connected": false, "humidity": 30, "temp": 20, "dryer": "on"}]}"#,
        ),
    ]);
    let told = look(&printer);
    assert_eq!(told["units"][0]["said"], "not connected");
    assert_eq!(told["units"][0]["off"], true);
    assert!(told["inbox"].as_str().unwrap().contains("no slicer inbox"));
}

#[test]
fn trouble_is_said_and_no_card_is_made_up() {
    let none = printer(&[]);
    let told = look(&none);
    assert!(
        told["problem"]
            .as_str()
            .unwrap()
            .contains("There is no multiACE")
    );
    assert_eq!(
        (&told["unreachable"], &told["units"]),
        (&json!(false), &Value::Null)
    );
    // No mock can be on port 1, as one can on a port that was let go.
    let address = "127.0.0.1:1";

    let multiace = session("Snapmaker U1 (0.4 nozzle) multiACE");
    let ask =
        |address: &str| (multiace.call("multiace_device", &json!({ "address": address }))).unwrap();
    assert_eq!(ask(address)["unreachable"], true);
    // A cloud's address is refused unasked.
    let cloud = ask("x.iot.us-west-2.amazonaws.com");
    assert!(cloud["problem"].as_str().unwrap().contains("cloud address"));

    // A plain U1 has none.
    let plain = session("Snapmaker U1 (0.4 nozzle)");
    let args = json!({ "address": address });
    assert!(plain.call("multiace_device", &args).is_err());
}
