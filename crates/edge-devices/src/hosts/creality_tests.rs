//! A Creality printer against `creality_mock` on 127.0.0.1, and what its
//! messages say, with the reference's own examples
//! (`printhost_devices_tests.cpp`, `creality_discovery_tests.cpp`).

use std::{
    sync::{Arc, Mutex, atomic::Ordering},
    time::{Duration, Instant},
};

use serde_json::{Value, json};

use super::{
    Connection, Failure, Host, Options, Progress, Timeouts, Upload,
    creality::*,
    creality_mock::{FOLDER, Mock, State, creality, k2_plus, k3, k3_holders, nearby},
    creality_search,
    flashforge_mock::Searched,
    mock::gcode,
    snapmaker::FileFilament,
};
use crate::ultranet::nearby::Place;

fn short() -> Timeouts {
    Timeouts {
        connect: Duration::from_millis(800),
        ask: Duration::from_secs(2),
        write: Duration::from_secs(2),
        answer: Duration::from_secs(2),
        start: Duration::from_millis(1500),
    }
}

fn host(mock: &Mock, model: &str) -> Creality {
    let connection = Connection {
        host_type: "crealityprint".into(),
        print_host: mock.http.address(),
        printer_model: model.into(),
        ..Connection::default()
    };
    let mut host = Creality::new(&connection, short()).unwrap();
    host.socket_port = mock.socket_port;
    host
}

fn plate(start: bool, slots: Vec<Matched>) -> Upload {
    Upload {
        name: "Small gear.gcode".into(),
        data: gcode(5000),
        start,
        options: Options {
            creality: Start {
                self_test: false,
                slots,
            },
            ..Options::default()
        },
    }
}

/// The `set` messages it was told.
fn told(state: &Arc<Mutex<State>>) -> Vec<Value> {
    let told = state.lock().unwrap().told.clone();
    (told.into_iter().filter(|one| one["method"] == "set")).collect()
}

fn filament(index: usize, kind: &str, color: &str, nozzle: f64) -> FileFilament {
    FileFilament {
        index,
        number: index + 1,
        color: color.into(),
        filament_type: kind.into(),
        used: true,
        nozzle,
        ..FileFilament::default()
    }
}

fn error(result: Result<(), Failure>) -> String {
    match result {
        Err(Failure::Error(error)) => error,
        other => panic!("{other:?}"),
    }
}

#[test]
fn test_says_what_is_there() {
    let (mock, state) = creality(k3());
    let k3 = host(&mock, "Creality K3");
    assert_eq!(k3.test(), Ok(()));
    assert_eq!(k3.test_ok(), "Connected to CrealityPrint successfully!");
    assert_eq!(mock.http.asked(), ["GET /info"]);
    for odd in ["<html>a router</html>", "[1]", ""] {
        state.lock().unwrap().garbage = Some(odd.into());
        assert!(
            k3.test().unwrap_err().contains("not as a Creality"),
            "{odd}"
        );
    }
    state.lock().unwrap().garbage = Some("x".repeat(600 << 10));
    assert!(k3.test().is_err());
}

#[test]
fn an_upload_alone_starts_nothing() {
    let (mock, state) = creality(k3());
    let progress = Progress::default();
    let sent = host(&mock, "Creality K3").upload(&plate(false, Vec::new()), &progress);
    assert_eq!(sent, Ok(()));
    assert!(progress.arrived.load(Ordering::Relaxed));
    assert_eq!(
        mock.http.asked(),
        ["GET /info", "POST /upload/Small_gear.gcode"]
    );
    let form = mock.http.got()[1].form();
    assert_eq!(form.len(), 1, "no path for a K3");
    assert_eq!(form[0].0, "file");
    assert_eq!(form[0].1.as_deref(), Some("Small_gear.gcode"));
    assert_eq!(form[0].2, *gcode(5000));
    assert!(state.lock().unwrap().told.is_empty());
}

#[test]
fn a_k3_starts_the_path_its_list_names() {
    for older in [false, true] {
        let (mock, state) = creality(State { older, ..k3() });
        let slots = vec![
            Matched {
                tool: 0,
                kind: "PLA".into(),
                color: "#F82D29".into(),
                box_id: 1,
                material: 0,
            },
            Matched {
                tool: 5,
                kind: "PETG".into(),
                color: "#FFFFFF".into(),
                box_id: 1,
                material: 2,
            },
        ];
        let progress = Progress::default();
        let sent = host(&mock, "Creality K3").upload(&plate(true, slots), &progress);
        assert_eq!(sent, Ok(()), "older: {older}");
        let path = format!("{FOLDER}/Small_gear.gcode");
        assert_eq!(
            told(&state),
            [
                json!({ "method": "set", "params": { "colorMatch": { "path": path, "list": [
                    { "id": "T1A", "type": "PLA", "color": "#F82D29", "boxId": 1, "materialId": 0 },
                    { "id": "T2B", "type": "PETG", "color": "#FFFFFF", "boxId": 1, "materialId": 2 },
                ] } } }),
                json!({ "method": "set", "params": { "multiColorPrint": { "gcode": path, "enableSelfTest": 0 } } }),
            ]
        );
        // The heartbeat was answered, in text.
        assert!(state.lock().unwrap().told.contains(&json!("ok")));
    }
}

#[test]
fn a_k2_starts_from_its_own_folder() {
    let (mock, state) = creality(k2_plus());
    let mut plate = plate(true, Vec::new());
    plate.options.creality.self_test = true;
    // The printer's own word goes before the preset's.
    let k2 = host(&mock, "Creality K1C");
    assert_eq!(k2.upload(&plate, &Progress::default()), Ok(()));
    assert_eq!(
        told(&state),
        [json!({ "method": "set", "params": {
            "opGcodeFile": "printprt:/mnt/UDISK/printer_data/gcodes/Small_gear.gcode", "enableSelfTest": 1,
        } })]
    );
    // It was not asked for its list.
    let asked = state.lock().unwrap().told.clone();
    assert!(
        asked
            .iter()
            .all(|one| one["params"]["reqGcodeFile"].is_null())
    );
    state.lock().unwrap().info = json!({ "model": "K1 SE" });
    state.lock().unwrap().para = k3().para;
    state.lock().unwrap().told.clear();
    assert_eq!(k2.upload(&plate, &Progress::default()), Ok(()));
    let path = told(&state)[0]["params"]["opGcodeFile"].clone();
    assert_eq!(
        path,
        "printprt:/usr/data/printer_data/gcodes/Small_gear.gcode"
    );
}

#[test]
fn a_file_that_is_never_listed_is_not_started() {
    let (mock, state) = creality(State {
        lists_after: None,
        ..k3()
    });
    let k3 = host(&mock, "Creality K3");
    let progress = Progress::default();
    let why = error(k3.upload(&plate(true, Vec::new()), &progress));
    assert!(why.contains("does not name it"), "{why}");
    assert!(progress.arrived.load(Ordering::Relaxed));
    assert_eq!(told(&state), Vec::<Value>::new());
    // One that answers with no list, or hangs up, is given up on sooner.
    for odd in [Some("<html>"), Some("{\"retGcodeFileInfo2\":7}"), None] {
        {
            let mut state = state.lock().unwrap();
            state.hangs_up = odd.is_none();
            state.garbage = odd.map(str::to_owned);
        }
        let begun = Instant::now();
        let found = k3.start_for_test("Small_gear.gcode");
        assert!(error(found).contains("where it is stored"), "{odd:?}");
        assert!(begun.elapsed() < Duration::from_millis(1400), "{odd:?}");
        assert_eq!(told(&state), Vec::<Value>::new());
    }
}

#[test]
fn a_start_is_believed_when_the_printer_is_at_work() {
    let (mock, state) = creality(State {
        starts: false,
        ..k3()
    });
    let k3 = host(&mock, "Creality K3");
    let why = error(k3.upload(&plate(true, Vec::new()), &Progress::default()));
    assert!(why.contains("does not say that it started"), "{why}");
    // An error that was there before is not this print's.
    state.lock().unwrap().para["err"]["errcode"] = json!(7);
    let why = error(k3.upload(&plate(true, Vec::new()), &Progress::default()));
    assert!(why.contains("does not say that it started"), "{why}");
    state.lock().unwrap().fails = 500;
    let why = error(k3.upload(&plate(true, Vec::new()), &Progress::default()));
    assert!(why.contains("(500)"), "{why}");
    // One at work is sent nothing that would start, and no file.
    let before = mock.http.got().len();
    for busy in [1, 5] {
        let mut now = state.lock().unwrap();
        now.para["state"] = json!(busy);
        now.para["printFileName"] = json!("other.gcode");
        now.told.clear();
        drop(now);
        let why = error(k3.upload(&plate(true, Vec::new()), &Progress::default()));
        assert!(why.contains("busy"), "{why}");
        assert_eq!(told(&state), Vec::<Value>::new());
    }
    let asked = mock.http.asked().split_off(before);
    assert_eq!(asked, ["GET /info", "GET /info"]);
}

#[test]
fn a_cancel_while_the_list_is_waited_for_starts_nothing() {
    let (mock, state) = creality(State {
        lists_after: None,
        ..k3()
    });
    let k3 = host(&mock, "Creality K3");
    let progress = Progress::default();
    let sent = std::thread::scope(|scope| {
        let sent = scope.spawn(|| k3.upload(&plate(true, Vec::new()), &progress));
        while !progress.arrived.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(5));
        }
        progress.cancel.store(true, Ordering::Relaxed);
        sent.join().unwrap()
    });
    assert_eq!(sent, Err(Failure::Cancelled));
    assert_eq!(told(&state), Vec::<Value>::new());
}

#[test]
fn a_model_nobody_knows_is_uploaded_to_only() {
    let (mock, _state) = creality(State {
        info: json!({ "model": "F999" }),
        ..k3()
    });
    assert!(!host(&mock, "Creality Ender-9").can_start());
    assert!(!host(&mock, "").can_start());
    for known in [
        "Creality K3",
        "Creality K2 Plus",
        "Creality K1 Max",
        "Creality SPARKX i7",
    ] {
        assert!(host(&mock, known).can_start(), "{known}");
    }
    let sent = host(&mock, "").upload(&plate(false, Vec::new()), &Progress::default());
    assert_eq!(sent, Ok(()));
    // Such a one is told a folder, as the reference does.
    assert_eq!(mock.http.got()[1].field("path").as_deref(), Some(""));
    assert_eq!(model_name("F039"), "K3");
    assert_eq!(model_name("Creality K3"), "K3");
    assert_eq!(model_name("K20"), "");
    assert!(may_have_cfs("Creality K3") && may_have_cfs("Creality K1 Max"));
    assert!(!may_have_cfs("Creality Ender-3 V3") && !may_have_cfs("Other K2 thing"));
}

#[test]
fn a_k3_says_what_feeds_it() {
    let (mock, state) = creality(k3());
    let host = host(&mock, "Creality K3");
    let feed = host.read_feed().unwrap();
    assert!(feed.k3 && feed.cfs && !feed.holders && feed.loaded());
    assert_eq!((feed.boxes, feed.variant.as_str()), (1, "CFS Nano"));
    let slots: Vec<_> = (feed.slots.iter())
        .map(|slot| {
            (
                slot.name.as_str(),
                slot.head.color.as_str(),
                slot.head.loaded,
            )
        })
        .collect();
    assert_eq!(
        slots,
        [
            ("CFS Nano 1A", "#FF1E1E", true),
            ("CFS Nano 1B", "#2E54DD", true),
            ("CFS Nano 1C", "#FFFFFF", true),
            ("CFS Nano 1D", "", false),
        ]
    );
    assert_eq!(feed.nozzles.len(), 4);
    assert_eq!(feed.nozzles[2].diameter, Some(0.4), "as text too");
    assert_eq!(feed.nozzles[2].kind, "PETG");
    assert_eq!(
        nozzle_note(&feed),
        "Nozzle 1: 0.4 mm, PLA; Nozzle 2: 0.4 mm, PLA; Nozzle 3: 0.4 mm, PETG; Nozzle 4: 0.4 mm"
    );
    // The sidebar's sync: the slots alone.
    assert_eq!(host.toolheads().unwrap().unwrap().len(), 4);

    // No CFS: a holder for each nozzle, in their places.
    *state.lock().unwrap() = k3_holders();
    let feed = host.read_feed().unwrap();
    assert!(feed.holders && !feed.cfs);
    let loaded: Vec<_> = feed.slots.iter().map(|slot| slot.head.loaded).collect();
    assert_eq!(loaded, [true, true, false, false]);
    assert_eq!(first_offer(&[filament(0, "ABS", "", 0.4)], &feed), [0]);
    assert!(matched(&[filament(0, "PLA", "", 0.4)], &[0], &feed).is_empty());

    // What cannot be read claims nothing.
    for odd in [
        "<html>",
        "{\"boxsInfo\":{\"materialBoxs\":7},\"nozzleList\":1,\"nozzleState\":[]}",
    ] {
        state.lock().unwrap().garbage = None;
        let message = serde_json::from_str(odd).unwrap_or_default();
        let feed = feed_in(&message, "K3");
        assert!(
            !feed.cfs && !feed.holders && feed.nozzles.is_empty(),
            "{odd}"
        );
    }
    // A longer message than it can be ends the connection, not the app.
    state.lock().unwrap().garbage = None;
    state.lock().unwrap().parts["boxsInfo"]["pad"] = json!("x".repeat(3 << 20));
    let feed = host.read_feed();
    assert!(feed.is_err() || !feed.unwrap().cfs);
    // A K2 shows its spool holder too, and no nozzles.
    *state.lock().unwrap() = k2_plus();
    let feed = host.read_feed().unwrap();
    assert_eq!(feed.model, "K2 Plus");
    assert!(feed.slots[0].external && feed.slots.len() == 5 && feed.nozzles.is_empty());
}

/// The reference's K3 with two nozzles of 0.4 mm and two of 0.6.
fn two_sizes() -> Value {
    json!({
        "boxsInfo": { "materialBoxs": [{ "id": 1, "materialBoxName": "MF049", "state": 1, "type": 0, "materials": [
            { "id": 0, "state": 1, "vendor": "Creality", "type": "PLA", "name": "Hyper PLA", "color": "#0ffffff" },
            { "id": 1, "state": 1, "vendor": "Generic", "type": "PETG", "name": "Generic PETG", "color": "#0000000" },
            { "id": 2, "state": 1, "vendor": "Generic", "type": "PLA", "name": "Generic PLA", "color": "#0ffffff" },
        ] }] },
        "nozzleList": { "nozzles": [
            { "id": 1, "diameter": 0.4 }, { "id": 2, "diameter": 0.4 },
            { "id": 3, "diameter": "0.6" }, { "id": 4, "diameter": 0.6 },
        ] },
        "nozzleFilament": [
            { "id": 1, "sources": [{ "boxId": 1, "slotId": 0 }, { "boxId": 1, "slotId": 1 }] },
            { "id": 2, "sources": [{ "boxId": 1, "slotId": 0 }] },
            { "id": 3, "sources": [{ "boxId": 1, "slotId": 1 }, { "boxId": 1, "slotId": 2 }] },
        ],
    })
}

#[test]
fn slots_are_offered_by_nozzle_material_and_colour() {
    let feed = feed_in(&two_sizes(), "K3");
    // The slot that feeds nozzles of both sizes is of none.
    let sizes: Vec<f64> = feed.slots.iter().map(|slot| slot.head.nozzle).collect();
    assert_eq!(sizes, [0.4, 0.0, 0.6, 0.0]);
    let offer = |kind: &str, size: f64| first_offer(&[filament(0, kind, "#FFFFFF", size)], &feed);
    assert_eq!(offer("PLA", 0.4), [0]);
    assert_eq!(offer("PLA", 0.6), [2]);
    assert_eq!(offer("pla", 0.0), [0]);
    assert_eq!(offer("TPU", 0.4), [-1]);
    // Two filaments of one material get two slots, each the nearer one.
    let two = [
        filament(0, "PLA", "#000000", 0.0),
        filament(1, "PLA", "#FFFFFF", 0.0),
    ];
    let mut offered = first_offer(&two, &feed);
    offered.sort_unstable();
    assert_eq!(offered, [0, 2]);
    // Three share.
    let three = [0, 1, 2].map(|at| filament(at, "PLA", "#FFFFFF", 0.0));
    assert!(
        first_offer(&three, &feed)
            .iter()
            .all(|slot| [0, 2].contains(slot))
    );
}

#[test]
fn what_does_not_fit_is_refused_or_asked() {
    let feed = feed_in(&two_sizes(), "K3");
    let of = |size: f64, slot: i32| findings(&[filament(0, "PLA", "", size)], &[slot], &feed, true);
    assert_eq!(of(0.4, 0), Findings::default());
    assert_eq!(of(0.4, -1).problems, ["Filament 1 has no CFS slot."]);
    assert!(of(0.4, 2).problems[0].contains("its CFS slot feeds a 0.6 mm nozzle"));
    assert!(of(0.8, 0).problems[0].contains("reports no nozzle of that size"));
    assert!(of(0.4, 3).questions[0].contains("as empty"));
    assert_eq!(
        of(0.4, 1).warnings,
        ["Filament 1 is PLA, and its slot holds PETG."]
    );
    // With a size that was not read it is asked, not refused.
    let mut fewer = two_sizes();
    fewer["nozzleList"]["nozzles"]
        .as_array_mut()
        .unwrap()
        .truncate(2);
    let asked = findings(
        &[filament(0, "PLA", "", 0.8)],
        &[0],
        &feed_in(&fewer, "K3"),
        true,
    );
    assert!(asked.problems.is_empty() && asked.questions.len() == 1);
    // Without a CFS each tool has the nozzle of its number.
    let mut holders = two_sizes();
    holders["boxsInfo"]["materialBoxs"] = json!([{ "id": 1, "state": 1, "type": 1, "materials": [{ "id": 0, "state": 1, "type": "PLA" }] }]);
    let asked = findings(
        &[filament(2, "PLA", "", 0.4)],
        &[-1, -1, 2],
        &feed_in(&holders, "K3"),
        true,
    );
    assert!(asked.problems.is_empty());
    assert!(asked.questions[0].contains("reports a 0.6 mm nozzle at position 3"));

    // A K2: the spool holder feeds all or nothing, and with "Use CFS" off
    // nothing is asked of the slots.
    let (mock, _state) = creality(k2_plus());
    let k2 = host(&mock, "Creality K2 Plus").read_feed().unwrap();
    let two = [filament(0, "PLA", "", 0.0), filament(1, "PLA", "", 0.0)];
    assert!(findings(&two, &[0, 1], &k2, true).problems[0].contains("external spool"));
    assert_eq!(
        findings(&two[..1], &[0], &k2, true).problems,
        Vec::<String>::new()
    );
    assert!(matched(&two[..1], &[0], &k2).is_empty());
    assert_eq!(findings(&two, &[-1, -1], &k2, false), Findings::default());
    assert_eq!(matched(&two, &[1, 2], &k2).len(), 2);
}

#[test]
fn the_list_of_files_is_read_in_both_forms() {
    let newer =
        |path: &str| json!({ "retGcodeFileInfo2": [1, null, { "name": "a.gcode", "path": path }] });
    let at = |message: &Value| listed(message, "a.gcode").flatten();
    assert_eq!(
        at(&newer("/x/gcodes/a.gcode")).as_deref(),
        Some("/x/gcodes/a.gcode")
    );
    assert_eq!(
        at(&newer("/x/gcodes")).as_deref(),
        Some("/x/gcodes/a.gcode")
    );
    for odd in ["", "x/a.gcode", "/x/../a.gcode", "/x\n/a.gcode"] {
        assert_eq!(listed(&newer(odd), "a.gcode"), Some(None), "{odd:?}");
    }
    let older = |info: &str| json!({ "result": { "retGcodeFileInfo": { "fileInfo": info } } });
    assert_eq!(
        at(&older("/m/usb:b.gcode:1;/m/usb/:a.gcode:5:0;")).as_deref(),
        Some("/m/usb/a.gcode")
    );
    for none in ["", "no separators", "/m:b.gcode:1;", ":;:;"] {
        assert_eq!(listed(&older(none), "a.gcode"), None, "{none:?}");
    }
    assert_eq!(listed(&json!({ "retGcodeFileInfo2": 5 }), "a.gcode"), None);
    assert_eq!(clean_name("My part:1;2 (b).gcode"), "My_part_1_2_(b).gcode");
}

#[test]
fn states_are_read_as_the_notes_have_them() {
    let of = |state: i64, file: &str, percent: i64, left: i64| {
        state_of(
            &json!({ "state": state, "printFileName": file, "printProgress": percent, "printLeftTime": left }),
        )
    };
    assert_eq!(of(1, "/a/b.gcode", 20, 60), "printing");
    assert_eq!(of(5, "b.gcode", 20, 60), "paused");
    assert_eq!(of(4, "b.gcode", 20, 0), "cancelled");
    assert_eq!(of(1, "b.gcode", 100, 60), "printing");
    assert_eq!(of(2, "b.gcode", 100, 0), "complete");
    assert_eq!(of(1, "", 0, 0), "standby");
    assert_eq!(state_of(&json!({ "printFileName": "b" })), "");
    assert_eq!(
        state_of(&json!({ "state": 0, "withSelfTest": 30 })),
        "preparing"
    );
    assert_eq!(error_of(&json!({ "err": { "errcode": 0 } })), None);
    assert_eq!(
        error_of(&json!({ "err": { "errcode": 500, "key": 121 } })),
        Some(500)
    );
}

#[test]
fn a_search_finds_what_answers() {
    let _only = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let answer = nearby("_Creality-0000001A2B._udp.local");
    assert_eq!(
        creality_search::services_in(&answer),
        ["_Creality-0000001A2B._udp.local"]
    );
    assert!(creality_search::services_in(&nearby("_printer._tcp.local")).is_empty());
    for length in 0..answer.len() {
        creality_search::services_in(&answer[..length]);
    }
    // A name that is where it is itself.
    let mut round = answer.clone();
    round[12..14].copy_from_slice(&[0xC0, 12]);
    assert!(creality_search::services_in(&round).is_empty());

    let searched = Searched::start(vec![vec![1; 40], answer.clone(), answer]);
    let time = Duration::from_millis(300);
    let found = creality_search::search(Place::Here(searched.port), time, short()).unwrap();
    assert_eq!(found.len(), 1);
    // Nothing answers at its address, so what it is stays open.
    assert_eq!(found[0].name, "Creality (1A2B)");
    assert_eq!(
        (found[0].address.as_str(), found[0].model.as_str()),
        ("127.0.0.1", "")
    );
    assert!(creality_search::search(Place::Nowhere, time, short()).is_err());
}
