//! A Flashforge printer's page, against `flashforge_mock` on 127.0.0.1.

use std::{
    io::{Read, Write},
    net::TcpListener,
    sync::{Arc, Mutex},
    time::Duration,
};

use serde_json::{Value, json};

use super::{Caps, Command, Device, Reading, SpeedCap, command_of, flashforge::*, gate};
use crate::hosts::{
    Connection, Timeouts,
    flashforge::Local,
    flashforge_mock::{CODE, SERIAL, State, creator_5_pro, flashforge},
    mock::Printer,
};

fn page(printer: &Printer, code: &str) -> Flashforge {
    let connection = Connection {
        host_type: "flashforge".into(),
        print_host: printer.address(),
        apikey: Some(code.into()),
        serial: SERIAL.into(),
        ..Connection::default()
    };
    let timeouts = Timeouts {
        connect: Duration::from_secs(2),
        ask: Duration::from_secs(2),
        write: Duration::from_secs(2),
        answer: Duration::from_secs(2),
        start: Duration::from_millis(150),
    };
    Flashforge {
        local: Local::new(&connection, timeouts).unwrap(),
        relays: Arc::default(),
        pictures: Arc::default(),
    }
}

struct Bench {
    page: Flashforge,
    printer: Printer,
    state: Arc<Mutex<State>>,
}

fn bench(change: impl FnOnce(&mut Value)) -> Bench {
    let mut state = creator_5_pro();
    change(&mut state.detail);
    let (printer, state) = flashforge(state);
    Bench {
        page: page(&printer, CODE),
        printer,
        state,
    }
}

impl Bench {
    fn seen(&self) -> (Caps, Reading) {
        let caps = self.page.caps().unwrap();
        let reading = self.page.read(&caps).unwrap();
        (caps, reading)
    }

    /// As the session does it: asked about, then sent.
    fn order(&self, args: Value) -> Result<String, String> {
        let mut command = match args["action"].as_str() {
            Some("holds") => self.page.holds(&args).unwrap()?,
            _ => command_of(&args)?,
        };
        let (caps, reading) = self.seen();
        let asked = gate(&mut command, &caps, &reading, "Workshop")?;
        self.page.command(&caps, &command)?;
        Ok(asked.lines.join("\n"))
    }

    fn told(&self) -> Vec<(String, Value)> {
        std::mem::take(&mut self.state.lock().unwrap().told)
    }

    fn set(&self, key: &str, value: Value) {
        self.state.lock().unwrap().detail[key] = value;
    }
}

fn printing(detail: &mut Value) {
    for (key, value) in [
        ("status", json!("printing")),
        ("printFileName", json!("Gear.gcode.3mf")),
        ("printProgress", json!(0.427)),
        ("estimatedTime", json!(4210.7)),
        ("printLayer", json!(41)),
        ("targetPrintLayer", json!(120)),
        ("nozzleTemps", json!([219.6, 60.0, 27, 27])),
        ("nozzleTargetTemps", json!([220, 0, 0, 0])),
        ("coolingFanSpeed", json!(70)),
    ] {
        detail[key] = value;
    }
    detail["matlStationInfo"]["currentSlot"] = json!(2);
}

#[test]
fn a_creator_5_pro_is_drawn_with_what_it_has() {
    let bench = bench(printing);
    let (caps, r) = bench.seen();
    assert_eq!(caps.family, "flashforge");
    let heaters: Vec<_> = (caps.heaters.iter())
        .map(|h| (h.label.as_str(), h.max, h.settable))
        .collect();
    assert_eq!(
        heaters,
        [
            ("T1", 320.0, true),
            ("T2", 320.0, true),
            ("T3", 320.0, true),
            ("T4", 320.0, true),
            ("Bed", 110.0, true),
            ("Chamber", 65.0, true),
        ]
    );
    assert_eq!(caps.fans.len(), 2);
    assert_eq!(caps.speed, Some(SpeedCap::Percent { min: 50, max: 150 }));
    assert!(caps.pause && caps.resume && caps.stop && caps.clear && caps.camera_frames);
    // What it has no command for.
    assert!(caps.jog.is_none() && caps.tools == 0 && !caps.storage && !caps.update);
    assert_eq!(
        (r.state.as_str(), r.percent, r.left),
        ("printing", Some(42), Some(4210))
    );
    assert_eq!((r.layer, r.total_layers), (Some(41), Some(120)));
    assert_eq!(r.file, "Gear.gcode.3mf");
    assert_eq!(r.heater("nozzle0").unwrap().target, 220.0);
    assert_eq!(r.heater("nozzle1").unwrap().now, 60.0);
    assert_eq!((r.light, r.speed), (Some(true), Some(100)));
    assert!(r.fans.contains(&("part".into(), 70)));
    let (name, slots) = &r.slots[0];
    assert_eq!((name.as_str(), slots.len()), ("IFS", 4));
    assert_eq!(
        slots.iter().map(|s| s.active).collect::<Vec<_>>(),
        [false, true, false, false]
    );
    assert_eq!(
        (slots[2].kind.as_str(), slots[2].color.as_str()),
        ("PETG", "#1B1B1B")
    );
    assert!(!slots[3].loaded);
}

#[test]
fn another_model_shows_only_what_is_its_own() {
    // A Creator 5: no sensor in its chamber.
    let bare = bench(|d| {
        d["pid"] = json!("28");
        d["model"] = json!("Creator 5");
        d["chamberTemp"] = json!(-108);
    });
    let (caps, r) = bare.seen();
    assert!(caps.heaters.iter().all(|h| h.id != "chamber"));
    assert!(r.heater("chamber").is_none());
    let mut heat = Command::Temperature {
        heater: "chamber".into(),
        target: 50.0,
    };
    assert!(gate(&mut heat, &caps, &r, "Workshop").is_err());
    // An Adventurer 5M: one nozzle, no slots, told in its own way.
    let older = bench(|d| {
        for key in ["nozzleTemps", "nozzleTargetTemps", "matlStationInfo"] {
            d.as_object_mut().unwrap().remove(key);
        }
        d["pid"] = json!("0x23");
        d["model"] = json!("Adventurer 5M");
        d["rightTemp"] = json!(25.5);
        d["rightTargetTemp"] = json!(0);
        d["chamberTemp"] = json!(0);
    });
    let (caps, r) = older.seen();
    let heaters: Vec<_> = caps
        .heaters
        .iter()
        .map(|h| (h.id.as_str(), h.max))
        .collect();
    assert_eq!(heaters, [("nozzle", 265.0), ("bed", 100.0)]);
    assert_eq!((caps.slots, caps.camera_frames), (None, false));
    assert!(r.slots.is_empty());
    older.state.lock().unwrap().ignored = vec!["temperatureCtl_cmd".into()];
    let _ = older.order(json!({ "action": "temperature", "heater": "nozzle", "target": 200 }));
    assert_eq!(
        older.told()[0].1,
        json!({ "platform": -200.0, "chamber": -200.0, "rightNozzle": 200.0, "leftNozzle": -200.0 })
    );
}

#[test]
fn a_heater_is_set_and_the_others_are_left_alone() {
    let bench = bench(|d| d["nozzleTargetTemps"] = json!([150, 0, 180, 0]));
    let heat = |heater: &str, target: f64| {
        bench.order(json!({ "action": "temperature", "heater": heater, "target": target }))
    };
    heat("nozzle2", 215.0).unwrap();
    assert_eq!(
        bench.told(),
        [(
            "temperatureCtl_cmd".into(),
            json!({ "platform": -200.0, "chamber": -200.0, "nozzles": [-1.0, -1.0, 215.0, -1.0] })
        )]
    );
    assert_eq!(
        bench.state.lock().unwrap().detail["nozzleTargetTemps"],
        json!([150, 0, 215.0, 0])
    );
    // Off: 0 for a nozzle, -100 for the bed and the chamber.
    heat("nozzle0", 0.0).unwrap();
    assert_eq!(bench.told()[0].1["nozzles"], json!([0.0, -1.0, -1.0, -1.0]));
    heat("bed", 60.0).unwrap();
    heat("bed", 0.0).unwrap();
    let bed: Vec<Value> = (bench.told().into_iter())
        .map(|(_, args)| args["platform"].clone())
        .collect();
    assert_eq!(bed, [json!(60.0), json!(-100.0)]);
    // Never above what the printer's profiles ask for.
    for (heater, most) in [("nozzle1", 320.0), ("bed", 110.0), ("chamber", 65.0)] {
        assert!(
            heat(heater, 9000.0)
                .unwrap()
                .contains(&format!("{most} °C"))
        );
    }
    let told = bench.told();
    assert_eq!(told[0].1["nozzles"], json!([-1.0, 320.0, -1.0, -1.0]));
    assert_eq!(told[1].1["platform"], json!(110.0));
    assert_eq!(told[2].1["chamber"], json!(65.0));
    assert!(heat("nozzle4", 200.0).is_err() && heat("bed", -5.0).is_err());
    assert!(bench.told().is_empty());
}

#[test]
fn a_print_is_paused_resumed_stopped_and_its_plate_cleared() {
    let bench = bench(printing);
    let order = |action: &str| bench.order(json!({ "action": action }));
    assert!(order("resume").is_err() && order("clear").is_err());
    order("pause").unwrap();
    order("resume").unwrap();
    order("stop").unwrap();
    assert!(order("stop").is_err(), "it is stopped");
    assert!(order("clear").unwrap().contains("empty?"));
    assert_eq!(bench.seen().1.state, "idle");
    let told: Vec<(String, Value)> = bench.told();
    let job = |action: &str| {
        (
            "jobCtl_cmd".to_owned(),
            json!({ "jobID": "", "action": action }),
        )
    };
    assert_eq!(
        told,
        [
            job("pause"),
            job("continue"),
            job("cancel"),
            (
                "stateCtrl_cmd".into(),
                json!({ "action": "setClearPlatform" })
            ),
        ]
    );
}

#[test]
fn speed_fans_and_light_are_told_alone() {
    let bench = bench(printing);
    bench
        .order(json!({ "action": "speed", "value": 900 }))
        .unwrap();
    bench
        .order(json!({ "action": "fan", "fan": "chamber", "percent": 40 }))
        .unwrap();
    bench
        .order(json!({ "action": "fan", "fan": "part", "percent": 0 }))
        .unwrap();
    bench
        .order(json!({ "action": "light", "on": false }))
        .unwrap();
    let told = bench.told();
    assert_eq!(
        told[0],
        (
            "printerCtl_cmd".into(),
            json!({ "speed": 150.0, "zAxisCompensation": -200.0, "chamberFan": -200.0, "coolingFan": -200.0 })
        )
    );
    assert_eq!(told[1].1["chamberFan"], json!(40.0));
    assert_eq!(told[1].1["speed"], json!(-200.0));
    assert_eq!(told[2].1["coolingFan"], json!(0.0));
    assert_eq!(
        told[3],
        ("lightControl_cmd".into(), json!({ "status": "close" }))
    );
    let (_, r) = bench.seen();
    assert_eq!((r.speed, r.light), (Some(150), Some(false)));
}

#[test]
fn success_without_an_effect_is_said() {
    let bench = bench(printing);
    bench.state.lock().unwrap().ignored = [
        "jobCtl_cmd",
        "temperatureCtl_cmd",
        "printerCtl_cmd",
        "lightControl_cmd",
    ]
    .map(str::to_owned)
    .to_vec();
    for args in [
        json!({ "action": "pause" }),
        json!({ "action": "stop" }),
        json!({ "action": "temperature", "heater": "bed", "target": 60 }),
        json!({ "action": "speed", "value": 120 }),
        json!({ "action": "fan", "fan": "part", "percent": 10 }),
        json!({ "action": "light", "on": false }),
    ] {
        assert_eq!(bench.order(args.clone()).unwrap_err(), UNCHANGED, "{args}");
    }
    // Each was sent once: nothing is tried again by itself.
    assert_eq!(bench.told().len(), 6);
}

#[test]
fn what_it_cannot_do_is_refused_and_never_sent() {
    let bench = bench(|_| {});
    for args in [
        json!({ "action": "home" }),
        json!({ "action": "jog", "axis": "z", "mm": 10 }),
        json!({ "action": "extrude", "mm": 10 }),
        json!({ "action": "tool", "index": 0 }),
        json!({ "action": "update", "version": "2" }),
        json!({ "action": "fan", "fan": "aux", "percent": 10 }),
    ] {
        assert!(bench.order(args.clone()).is_err(), "{args}");
    }
    assert!(bench.printer.got().iter().all(|got| got.url != "/control"));
}

#[test]
fn a_slot_is_told_one_of_the_printer_s_own_materials_and_colours() {
    let bench = bench(|d| {
        d["matlStationInfo"]["slotInfos"][0]["materialColor"] = json!("#F02020");
    });
    let dialog = bench
        .page
        .slot(&json!({ "unit": 0, "slot": 0 }))
        .unwrap()
        .unwrap();
    // Its colour is none of the printer's: the nearest is offered as that.
    assert_eq!(
        (&dialog["color"], &dialog["exact"]),
        (&json!("#F82D29"), &json!(false))
    );
    assert_eq!(dialog["filament"], "PLA");
    assert_eq!(dialog["palette"].as_array().unwrap().len(), 24);
    assert_eq!(dialog["filaments"].as_array().unwrap().len(), 21);
    let holds = |slot: u64, kind: &str, color: &str| {
        bench.order(
            json!({ "action": "holds", "unit": 0, "slot": slot, "filament": kind, "color": color }),
        )
    };
    let asked = holds(1, "PETG-CF", "#4caaf8").unwrap();
    assert!(asked.contains("PETG-CF, Blue"), "{asked}");
    assert_eq!(
        bench.told(),
        [(
            "msConfig_cmd".into(),
            json!({ "slot": 2, "mt": "PETG-CF", "rgb": "#4CAAF8" })
        )]
    );
    // Not one of the lists, an empty slot, none at all.
    assert!(holds(1, "PLA", "#123456").is_err());
    assert!(holds(1, "Unobtainium", "#FFFFFF").is_err());
    assert!(holds(3, "PLA", "#FFFFFF").is_err());
    assert!(holds(4, "PLA", "#FFFFFF").is_err());
    // Nor while it prints.
    bench.set("status", json!("printing"));
    assert!(holds(1, "PLA", "#FFFFFF").is_err());
    assert!(bench.page.slot(&json!({ "slot": 0 })).unwrap().is_err());
    assert!(bench.told().is_empty());
}

#[test]
fn hostile_answers_do_no_harm() {
    let bench = bench(|d| {
        d["status"] = json!("printing");
        d["printProgress"] = json!(7e30);
        d["estimatedTime"] = json!(-1e300);
        d["printLayer"] = json!("nineteen");
        d["printFileName"] = json!("x\u{7}".repeat(100_000));
        d["nozzleTemps"] = json!([null, "212.5", 1e99, {}]);
        d["coolingFanSpeed"] = json!(-9e9);
        d["lightStatus"] = json!(5);
        d["errorCode"] = json!("E0162");
        d["matlStationInfo"]["currentSlot"] = json!(-1);
    });
    let (caps, r) = bench.seen();
    assert_eq!((r.percent, r.left, r.layer), (Some(100), None, None));
    assert!(r.file.len() <= 200 && !r.file.contains('\u{7}'));
    assert_eq!(r.heater("nozzle1").unwrap().now, 212.5);
    assert!(r.heater("nozzle0").is_none());
    assert!(r.fans.contains(&("part".into(), 0)));
    assert_eq!((r.light, caps.light), (None, None));
    assert!(r.message.contains("E0162"));
    // A wrong code says so, and shows neither it nor the serial number.
    let wrong = page(&bench.printer, "ffffffff").caps().unwrap_err();
    assert!(wrong.contains("check code") && !wrong.contains("ffffffff") && !wrong.contains(SERIAL));
    bench.state.lock().unwrap().garbage = Some("<html>".into());
    assert!(bench.page.caps().is_err());
}

#[test]
fn the_picture_of_the_file_is_read_once() {
    let bench = bench(printing);
    let number = bench.seen().1.picture.unwrap();
    assert_eq!(bench.seen().1.picture, Some(number));
    for _ in 0..3 {
        let picture = bench.page.picture(number).unwrap();
        assert!(picture.starts_with("data:image/png;base64,"));
    }
    let asked = bench.printer.got();
    assert_eq!(
        asked.iter().filter(|got| got.url == "/gcodeThumb").count(),
        1
    );
}

#[test]
fn the_camera_is_read_from_the_printer_s_own_address_alone() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let asked = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        let mut head = [0; 512];
        let got = socket.read(&mut head).unwrap();
        let _ = socket.write_all(
            b"HTTP/1.0 200 OK\r\nContent-Type: multipart/x-mixed-replace\r\n\r\n--b\r\n\r\n\xFF\xD8\xFFpicture\xFF\xD9",
        );
        std::thread::sleep(Duration::from_millis(500));
        String::from_utf8_lossy(&head[..got]).into_owned()
    });
    let bench = bench(|d| {
        d["cameraStreamUrl"] = json!(format!("http://127.0.0.1:{port}/?action=stream"));
    });
    bench.page.camera("start", &Value::Null).unwrap();
    let mut frame = Value::Null;
    for _ in 0..100 {
        frame = bench.page.camera("frame", &Value::Null).unwrap();
        if frame["picture"].is_string() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(
        frame["picture"]
            .as_str()
            .unwrap()
            .starts_with("data:image/jpeg")
    );
    bench.page.camera("stop", &Value::Null).unwrap();
    assert!(asked.join().unwrap().starts_with("GET /?action=stream "));
    // One named elsewhere, or not over HTTP, is the printer's own.
    for said in ["http://192.0.2.7:80/x", "rtsp://127.0.0.1/live", ""] {
        bench.set("cameraStreamUrl", json!(said));
        let at = bench.page.camera_at();
        assert_eq!(
            (at.host.as_str(), at.port, at.path.as_str()),
            ("127.0.0.1", 8080, "/?action=stream")
        );
    }
}
