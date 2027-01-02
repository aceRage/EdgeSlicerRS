//! Sending to a Flashforge printer, against `flashforge_mock` on 127.0.0.1.

use std::{
    sync::{Arc, atomic::Ordering},
    time::Duration,
};

use serde_json::{Value, json};

use super::{
    Connection, Failure, Host, Options, Progress, Timeouts, Toolhead, Upload,
    flashforge::*,
    flashforge_mock::{CODE, SERIAL, Searched, State, creator_5_pro, flashforge, nearby},
    make,
    mock::{Got, Printer, nothing_answered},
    snapmaker::FileFilament,
};
use crate::ultranet::nearby::Place;

fn quick() -> Timeouts {
    Timeouts {
        connect: Duration::from_secs(2),
        ask: Duration::from_secs(2),
        write: Duration::from_secs(2),
        answer: Duration::from_secs(2),
        start: Duration::from_millis(400),
    }
}

fn connection(address: &str) -> Connection {
    Connection {
        host_type: "flashforge".into(),
        print_host: address.into(),
        apikey: Some(CODE.into()),
        serial: SERIAL.into(),
        printer_model: "Flashforge Creator 5 Pro".into(),
        ..Connection::default()
    }
}

fn host(printer: &Printer) -> Flashforge {
    Flashforge::new(&connection(&printer.address()), quick()).unwrap()
}

/// No sentence shows what opens the printer.
fn safe(said: &str) -> &str {
    assert!(!said.contains(CODE) && !said.contains(SERIAL), "{said}");
    said
}

fn filament(index: usize, kind: &str, color: &str) -> FileFilament {
    FileFilament {
        index,
        number: index + 1,
        color: color.into(),
        filament_type: kind.into(),
        used: true,
        ..FileFilament::default()
    }
}

fn slot(index: usize, kind: &str, color: &str) -> Toolhead {
    Toolhead {
        index,
        filament_type: kind.into(),
        color: color.into(),
        loaded: !kind.is_empty(),
        ..Toolhead::default()
    }
}

fn sliced(start: bool, options: Options) -> Upload {
    Upload {
        name: "Kyogre x10 (ü).3mf".into(),
        data: Arc::new(b"PK\x03\x04 a sliced plate".repeat(2000)),
        start,
        options,
    }
}

#[test]
fn the_test_asks_the_printer_what_it_is() {
    let (printer, _) = flashforge(creator_5_pro());
    let host = host(&printer);
    host.test().unwrap();
    assert_eq!(
        host.test_ok(),
        "Connected to Flashforge local API successfully."
    );
    let got = &printer.got()[0];
    assert_eq!((got.method.as_str(), got.url.as_str()), ("POST", "/detail"));
    assert_eq!(
        serde_json::from_slice::<Value>(&got.body).unwrap(),
        json!({ "serialNumber": SERIAL, "checkCode": CODE })
    );
    // The check code is not sent as another host's key as well.
    assert_eq!(got.header("X-Api-Key"), None);
}

#[test]
fn each_refusal_says_what_to_do() {
    let (printer, state) = flashforge(creator_5_pro());
    let mut wrong = connection(&printer.address());
    let test = |connection: &Connection| {
        let host = make(connection, quick())?;
        host.test().map_err(|why| host.test_failed(&why))
    };
    wrong.apikey = Some("ffffffff".into());
    let said = test(&wrong).unwrap_err();
    assert!(safe(&said).contains("does not accept this check code"));
    assert!(!said.contains("ffffffff"));
    let mut other = connection(&printer.address());
    other.serial = "SNMOCK0000002".into();
    assert!(safe(&test(&other).unwrap_err()).contains("another serial number"));
    state.lock().unwrap().lan = false;
    let said = test(&connection(&printer.address())).unwrap_err();
    assert!(safe(&said).contains("turn on LAN-only mode"), "{said}");
    // Nothing is asked without both.
    let asked = printer.got().len();
    for (serial, code) in [("", Some(CODE)), (SERIAL, None), (SERIAL, Some(" "))] {
        let missing = Connection {
            serial: serial.into(),
            apikey: code.map(str::to_owned),
            ..connection(&printer.address())
        };
        assert_eq!(make(&missing, quick()).err().unwrap(), NEEDS_BOTH);
    }
    // Nor with one that would end a header early.
    let split = Connection {
        apikey: Some("0f1e\r\nX: y".into()),
        ..connection(&printer.address())
    };
    assert!(make(&split, quick()).is_err());
    assert_eq!(printer.got().len(), asked);
}

#[test]
fn what_is_no_answer_is_said() {
    let (printer, state) = flashforge(creator_5_pro());
    let host = host(&printer);
    for garbage in ["page not found", "", "[1,2]", "null", "{\"code\":"] {
        state.lock().unwrap().garbage = Some(garbage.into());
        assert_eq!(
            host.test().unwrap_err(),
            "Flashforge returned an invalid JSON response.",
            "{garbage}"
        );
    }
    // A detail that is none.
    state.lock().unwrap().garbage = Some(json!({ "code": 0, "detail": 5 }).to_string());
    assert!(host.test().is_err());
    // More than an answer can be.
    state.lock().unwrap().garbage = Some(format!("{{\"a\":\"{}\"}}", "x".repeat(3 << 20)));
    assert!(host.test().is_err());
    // An unknown code, with what the printer says but not its secrets; the
    // code also as text, and under its other name.
    for body in [
        json!({ "code": "7", "message": format!("no {CODE} {SERIAL}\u{7}") }),
        json!({ "err": 7, "msg": format!("no {CODE} {SERIAL}") }),
    ] {
        state.lock().unwrap().garbage = Some(body.to_string());
        assert_eq!(
            safe(&host.test().unwrap_err()),
            "Flashforge local API error 7: no … …"
        );
    }
    let gone = Connection {
        print_host: "127.0.0.1:1".into(),
        ..connection("")
    };
    let error = Flashforge::new(&gone, quick()).unwrap().test().unwrap_err();
    assert!(nothing_answered(&error), "{error}");
}

#[test]
fn the_interface_is_on_its_own_port() {
    for (typed, base) in [
        ("192.168.7.9", "http://192.168.7.9:8898/"),
        ("http://printer.local/", "http://printer.local:8898/"),
        (
            "https://me:secret@192.168.7.9/page",
            "http://192.168.7.9:8898/",
        ),
        ("192.168.7.9:9000", "http://192.168.7.9:9000/"),
        ("http://[fe80::1]/", "http://[fe80::1]:8898/"),
    ] {
        assert_eq!(address(typed).unwrap().base, base);
    }
    assert!(address("a b").is_err());
}

fn sent(printer: &Printer) -> Got {
    let got = printer.got();
    let mut files = got.into_iter().filter(|got| got.url == "/uploadGcode");
    let one = files.next().expect("a file sent");
    assert!(files.next().is_none(), "sent twice");
    one
}

fn mappings(got: &Got) -> Value {
    let text = got.header("materialMappings").unwrap();
    serde_json::from_slice(&super::from_base64(text).unwrap()).unwrap()
}

#[test]
fn a_print_is_sent_with_its_choices_and_seen_to_start() {
    let (printer, state) = flashforge(creator_5_pro());
    let host = host(&printer);
    let slots = host.toolheads().unwrap().unwrap();
    let file = [
        filament(0, "PLA", "#2E54DD"),
        filament(2, "PETG", "#000000"),
    ];
    let file = [
        file[0].clone(),
        FileFilament {
            used: false,
            ..filament(1, "ABS", "")
        },
        file[1].clone(),
    ];
    let mapping = first_offer(&file, &slots, false);
    assert_eq!(mapping, [1, -1, 2]);
    let upload = sliced(
        true,
        Options {
            leveling: true,
            flow_calibrate: true,
            station: true,
            slots: matched(&file, &mapping, &slots),
            ..Options::default()
        },
    );
    let progress = Progress::default();
    host.upload(&upload, &progress).unwrap();
    assert!(progress.arrived.load(Ordering::Relaxed));
    let got = sent(&printer);
    let header = |name: &str| got.header(name).unwrap().to_owned();
    assert_eq!(header("serialNumber"), SERIAL);
    assert_eq!(header("checkCode"), CODE);
    assert_eq!(header("fileSize"), upload.data.len().to_string());
    for (name, value) in [
        ("printNow", "true"),
        ("levelingBeforePrint", "true"),
        ("flowCalibration", "true"),
        ("firstLayerInspection", "false"),
        ("timeLapseVideo", "false"),
        ("useMatlStation", "true"),
        ("gcodeToolCnt", "2"),
    ] {
        assert_eq!(header(name), value, "{name}");
    }
    assert_eq!(
        mappings(&got),
        json!([
            { "toolId": 0, "slotId": 2, "materialName": "PLA", "toolMaterialColor": "#2E54DD", "slotMaterialColor": "#2E54DD" },
            { "toolId": 2, "slotId": 3, "materialName": "PETG", "toolMaterialColor": "#000000", "slotMaterialColor": "#1B1B1B" },
        ])
    );
    let form = got.form();
    assert_eq!(form.len(), 1);
    assert_eq!(form[0].0, "gcodeFile");
    assert_eq!(form[0].1.as_deref(), Some("Kyogre x10 (ü).gcode.3mf"));
    assert_eq!(form[0].2, *upload.data);
    assert_eq!(state.lock().unwrap().detail["status"], "heating");
}

#[test]
fn a_file_alone_leaves_no_mapping_behind() {
    let (printer, state) = flashforge(creator_5_pro());
    let options = Options {
        leveling: true,
        station: true,
        slots: vec![Matched::default()],
        ..Options::default()
    };
    host(&printer)
        .upload(&sliced(false, options), &Progress::default())
        .unwrap();
    let got = sent(&printer);
    assert_eq!(got.header("printNow"), Some("false"));
    assert_eq!(got.header("useMatlStation"), Some("false"));
    assert_eq!(got.header("gcodeToolCnt"), Some("0"));
    assert_eq!(mappings(&got), json!([]));
    assert_eq!(state.lock().unwrap().detail["status"], "ready");
}

#[test]
fn success_alone_is_not_taken_for_a_start() {
    let (printer, _) = flashforge(State {
        starts: false,
        ..creator_5_pro()
    });
    let progress = Progress::default();
    let Err(Failure::Error(said)) =
        host(&printer).upload(&sliced(true, Options::default()), &progress)
    else {
        panic!("it did not start");
    };
    assert!(said.contains("does not say that it started"), "{said}");
    // The file is there, whatever became of the start.
    assert!(progress.arrived.load(Ordering::Relaxed));
}

#[test]
fn a_busy_printer_is_sent_nothing() {
    let (printer, state) = flashforge(creator_5_pro());
    let host = host(&printer);
    for status in ["printing", "pause", "heating", "pausing"] {
        state.lock().unwrap().detail["status"] = json!(status);
        let Err(Failure::Error(said)) =
            host.upload(&sliced(true, Options::default()), &Progress::default())
        else {
            panic!("{status}");
        };
        assert!(said.contains("The printer is busy"), "{said}");
    }
    assert!(printer.got().iter().all(|got| got.url == "/detail"));
    // A state nobody knows is left to the printer, which says it is busy.
    state.lock().unwrap().detail["status"] = json!("dreaming");
    assert_eq!(
        host.upload(&sliced(true, Options::default()), &Progress::default()),
        Err(Failure::Error(
            "The printer is busy. Wait until it is done, or finish what is open on its screen, then try again.".into()
        ))
    );
}

#[test]
fn a_cancel_sends_no_more() {
    let (printer, _) = flashforge(creator_5_pro());
    let progress = Progress::default();
    progress.cancel.store(true, Ordering::Relaxed);
    assert_eq!(
        host(&printer).upload(&sliced(true, Options::default()), &progress),
        Err(Failure::Cancelled)
    );
    assert!(printer.got().iter().all(|got| got.url == "/detail"));
}

#[test]
fn names_are_made_as_the_printer_takes_them() {
    // tests/slic3rutils/flashforge_tests.cpp.
    for (name, sent) in [
        ("cube.3mf", "cube.gcode.3mf"),
        ("cube.gcode", "cube.gcode.3mf"),
        ("cube", "cube.gcode.3mf"),
        ("cube.gcode.3mf", "cube.gcode.3mf"),
        ("cube.GCODE.3MF", "cube.GCODE.3MF"),
        ("", "print.gcode.3mf"),
        ("Gear v1.5", "Gear v1.5.gcode.3mf"),
        ("Zahnrad ü.3mf", "Zahnrad ü.gcode.3mf"),
        ("ü", "ü.gcode.3mf"),
    ] {
        assert_eq!(sliced_name(name), sent, "{name}");
    }
    for (name, sent) in [
        (
            "stylized dragon(1)_PLA_3h37m.gcode.3mf",
            "stylized dragon(1)_PLA_3h37m.gcode.3mf",
        ),
        ("a=b#c?.gcode.3mf", "a_b_c_.gcode.3mf"),
        ("dir/plate 1.gcode.3mf", "plate 1.gcode.3mf"),
        ("a\r\nb.gcode", "a__b.gcode"),
        ("***.gcode.3mf", "print.gcode.3mf"),
        ("漢字.gcode.3mf", "漢字.gcode.3mf"),
    ] {
        assert_eq!(clean_name(name), sent, "{name}");
    }
}

#[test]
fn the_slots_are_read_however_they_are_written() {
    let detail = creator_5_pro().detail;
    let read = slots(&detail).unwrap();
    assert_eq!(read.len(), 4);
    assert_eq!(read[0], slot(0, "PLA", "#F82D29"));
    assert!(!read[3].loaded);
    // Capital letters, numbers as text, no number for a slot.
    let other = json!({
        "HasMatlStation": "1",
        "MatlStationInfo": { "SlotInfos": [
            { "SlotId": "2", "HasFilament": 1, "MaterialName": "ABS", "MaterialColor": "00ff00" },
            { "HasFilament": true, "MaterialName": "PLA", "MaterialColor": "green" },
        ] },
    });
    assert_eq!(
        slots(&other).unwrap(),
        [slot(1, "ABS", "#00FF00")],
        "the second would be slot 2 again"
    );
    // No station at all.
    assert_eq!(slots(&json!({ "hasMatlStation": false })), None);
    assert_eq!(slots(&json!({ "matlStationInfo": null })), None);
    // Hostile numbers and sizes.
    let many: Vec<Value> = (0..5000)
        .map(|i| json!({ "slotId": i64::MAX - i, "materialName": "x".repeat(9999) }))
        .collect();
    assert_eq!(
        slots(&json!({ "matlStationInfo": { "slotInfos": many } })),
        Some(Vec::new())
    );
}

#[test]
fn each_filament_is_offered_its_own_slot() {
    let red = [
        slot(0, "PLA", "#FF0000"),
        slot(1, "PLA", "#AA0000"),
        slot(2, "PETG", "#FF0000"),
    ];
    // Both are nearest to slot 1: the nearer one gets it.
    let file = [
        filament(0, "PLA", "#E00000"),
        filament(1, "PLA+", "#FF0000"),
    ];
    assert_eq!(first_offer(&file, &red, false), [1, 0]);
    // By tool where the person put them on tools.
    assert_eq!(first_offer(&file, &red, true), [0, 1]);
    // Three of two: one is shared, and that is said.
    let three = [
        filament(0, "PLA", "#FF0000"),
        filament(1, "PLA", "#AA0000"),
        filament(2, "PLA", "#FE0000"),
    ];
    let mapping = first_offer(&three, &red, false);
    assert_eq!(mapping, [0, 1, 0]);
    assert_eq!(mapping_problem(&three, &mapping, Some(&red)), None);
    assert_eq!(
        mapping_warnings(&three, &mapping),
        ["Filaments 1, 3 all print from slot 1."]
    );
    // None that fits.
    let nylon = [filament(0, "PA", "#FF0000")];
    assert_eq!(first_offer(&nylon, &red, false), [-1]);
}

#[test]
fn a_mapping_is_refused_as_the_reference_refuses_it() {
    let slots = [slot(0, "PLA", "#FF0000"), slot(1, "", "")];
    let file = [filament(0, "PLA", "#FF0000"), filament(1, "PLA", "#0000FF")];
    let problem = |mapping: &[i32]| mapping_problem(&file, mapping, Some(&slots)).unwrap();
    assert!(problem(&[0, -1]).contains("must be assigned to an IFS slot"));
    assert!(problem(&[0]).contains("must be assigned to an IFS slot"));
    assert!(problem(&[0, 1]).contains("a loaded IFS slot"));
    let wrong = [filament(0, "PETG", "")];
    assert!(
        mapping_problem(&wrong, &[0], Some(&slots))
            .unwrap()
            .contains("must match the material")
    );
    assert!(
        mapping_problem(&file, &[], None)
            .unwrap()
            .contains("Enable IFS")
    );
    assert_eq!(mapping_problem(&file[..1], &[], None), None);
    let fifth = [filament(4, "PLA", "")];
    assert_eq!(
        mapping_problem(&fifth, &[-1, -1, -1, -1, 0], Some(&slots)).unwrap(),
        "Filament 5 prints on tool 5, and the printer has four."
    );
    for (name, same) in [
        ("PLA Silk", "SILK"),
        ("PLA-CF", "PLACF"),
        ("petg-cf", "PETGCF"),
        ("ASA", "ABS"),
        ("TPU-95A", "TPU"),
        ("PA-CF", "PACF"),
    ] {
        assert_eq!(material(name), same);
    }
}

#[test]
fn a_search_asks_only_where_it_is_told() {
    let asked = Searched::start(vec![
        nearby("Workshop", SERIAL, 41),
        vec![1; 40],
        nearby("", "", 40),
    ]);
    let found = search(Place::Here(asked.port), Duration::from_millis(300)).unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(
        (
            found[0].name.as_str(),
            found[0].serial.as_str(),
            found[0].model
        ),
        ("Workshop", SERIAL, "Flashforge Creator 5 Pro")
    );
    assert_eq!(found[0].address, "127.0.0.1");
    // Nobody there.
    let nobody = Searched::start(Vec::new());
    assert_eq!(
        search(Place::Here(nobody.port), Duration::from_millis(60)),
        Ok(Vec::new())
    );
    // A test build's own place is nowhere, and an agent's copy never asks
    // the network.
    assert_eq!(place(), Place::Nowhere);
    assert!(search(Place::Nowhere, Duration::ZERO).is_err());
    crate::test_mode::during(|| {
        assert!(search(Place::Network, Duration::ZERO).is_err());
    });
}

#[test]
fn a_file_on_the_printer_is_listed_shown_and_printed_again() {
    let (printer, state) = flashforge(creator_5_pro());
    let host = host(&printer);
    let files = host.files().unwrap().unwrap();
    let names: Vec<&str> = files.iter().map(|file| file.name.as_str()).collect();
    assert_eq!(names, ["Gear.gcode.3mf", "Old bracket.gcode"]);
    assert!(
        files
            .iter()
            .all(|file| file.printable && file.print_time.is_none())
    );
    let picture = host.thumbnail("Gear.gcode.3mf").unwrap().unwrap();
    assert_eq!(picture, super::mock::PNG);
    assert!(host.thumbnail("None.gcode").unwrap().is_err());
    // Nothing on the printer is deleted.
    assert!(host.delete("Gear.gcode.3mf").is_err());

    let options = Options {
        leveling: true,
        ..Options::default()
    };
    let check = host.start_check("Gear.gcode.3mf", &options).unwrap();
    assert!(!check.busy);
    assert!(check.advice.starts_with("Leveling before print\n"));
    assert!(
        check
            .advice
            .ends_with("T1 → 1: PLA\nT2 → 2: PLA\nT3 → 3: PETG")
    );
    // The slots are others than the person read.
    let slots = |state: &mut State, kind: &str| {
        state.detail["matlStationInfo"]["slotInfos"][0]["materialName"] = json!(kind);
    };
    slots(&mut state.lock().unwrap(), "ABS");
    let changed = host.print_confirmed("Gear.gcode.3mf", &options, &check.advice);
    assert!(changed.unwrap_err().contains("changed since"));
    slots(&mut state.lock().unwrap(), "PLA");
    assert!(printer.got().iter().all(|got| got.url != "/printGcode"));
    host.print_confirmed("Gear.gcode.3mf", &options, &check.advice)
        .unwrap();
    let got = printer.got();
    let sent = got.iter().find(|got| got.url == "/printGcode").unwrap();
    let sent: Value = serde_json::from_slice(&sent.body).unwrap();
    assert_eq!(
        (&sent["fileName"], &sent["levelingBeforePrint"]),
        (&json!("Gear.gcode.3mf"), &json!(true))
    );
    assert_eq!(sent["materialMappings"][2]["slotId"], 3);
    assert_eq!(sent["materialMappings"].as_array().unwrap().len(), 3);
    // Now it prints: nothing goes over it.
    let check = host.start_check("Old bracket.gcode", &options).unwrap();
    assert!(check.busy && check.advice.is_empty());
    assert!(
        host.print_confirmed("Old bracket.gcode", &options, "")
            .is_err()
    );
}

#[test]
fn a_file_s_own_filaments_are_read_where_the_printer_tells_them() {
    let detail = |tools: Value| {
        json!({ "code": 0, "gcodeListDetail": [
            { "gcodeFileName": "Vase.3mf", "printingTime": 3600, "totalFilamentWeight": 12.5, "gcodeToolDatas": tools },
            { "gcodeFileName": "bad\u{7}name.3mf" }, 7, { "gcodeFileName": "" },
        ] })
    };
    let all = files_in(&detail(json!([
        { "toolId": 2, "materialName": "PLA", "materialColor": "#2E54DD" },
        { "toolId": 2, "materialName": "PLA" }, { "toolId": 9e18 }, { "toolId": -1 },
    ])));
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].0.print_time, Some(3600));
    assert_eq!(all[0].0.filament_type, "PLA");
    assert_eq!((all[0].1.len(), all[0].1[0].index), (1, 2));
}
