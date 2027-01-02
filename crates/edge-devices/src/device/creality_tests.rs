//! A Creality printer's page, against `creality_mock` on 127.0.0.1.

use std::{
    io::{Read, Write},
    net::TcpListener,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use serde_json::{Value, json};

use super::{Caps, Command, Device, JogCap, Reading, command_of, creality::*, gate};
use crate::hosts::{
    Connection, Host, Options, Timeouts,
    creality::Creality,
    creality_mock::{FOLDER, Mock, State, creality, k2_plus, k3, k3_holders, printing},
};

struct Bench {
    page: CrealityPage,
    _mock: Mock,
    state: Arc<Mutex<State>>,
}

/// A port nothing listens on.
fn closed() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.local_addr().unwrap().port()
}

fn bench(state: State) -> Bench {
    let (mock, state) = creality(state);
    let connection = Connection {
        host_type: "crealityprint".into(),
        print_host: mock.http.address(),
        ..Connection::default()
    };
    let timeouts = Timeouts {
        connect: Duration::from_millis(800),
        ask: Duration::from_secs(2),
        write: Duration::from_secs(2),
        answer: Duration::from_secs(2),
        start: Duration::from_millis(900),
    };
    let mut host = Creality::new(&connection, timeouts).unwrap();
    host.socket_port = mock.socket_port;
    Bench {
        page: CrealityPage {
            host,
            relays: Arc::default(),
            camera_port: closed(),
        },
        _mock: mock,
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
        let mut command = command_of(&args)?;
        let (caps, reading) = self.seen();
        let asked = gate(&mut command, &caps, &reading, "Workshop")?;
        self.page.command(&caps, &command)?;
        Ok(asked.lines.join("\n"))
    }

    /// The `set` messages since the last look.
    fn told(&self) -> Vec<Value> {
        let told = std::mem::take(&mut self.state.lock().unwrap().told);
        (told.into_iter())
            .filter(|one| one["method"] == "set")
            .map(|one| one["params"].clone())
            .collect()
    }

    fn say(&self, key: &str, value: Value) {
        self.state.lock().unwrap().para[key] = value;
    }
}

fn heat(heater: &str, target: f64) -> Value {
    json!({ "action": "temperature", "heater": heater, "target": target })
}

#[test]
fn a_k3_is_drawn_with_what_it_says() {
    let bench = bench(printing(k3()));
    let (caps, r) = bench.seen();
    assert_eq!(caps.family, "creality");
    let heaters: Vec<_> = (caps.heaters.iter())
        .map(|h| (h.label.as_str(), h.max, h.settable))
        .collect();
    // Which of its four the one command for a nozzle would heat is not known.
    assert_eq!(
        heaters,
        [
            ("Nozzle 1", 300.0, false),
            ("Nozzle 2", 300.0, false),
            ("Nozzle 3", 300.0, false),
            ("Nozzle 4", 300.0, false),
            ("Bed", 110.0, true),
            ("Chamber", 60.0, false),
        ]
    );
    assert!(caps.fans.len() == 3 && caps.fans.iter().all(|fan| !fan.settable));
    assert!(caps.pause && caps.resume && caps.stop && !caps.clear && caps.home_only);
    assert!(!caps.storage && !caps.update && caps.tools == 0);
    assert_eq!(
        caps.jog,
        Some(JogCap {
            z_label: "Z".into(),
            extrude: false
        })
    );
    assert_eq!(
        (r.state.as_str(), r.said.as_str(), r.file.as_str()),
        ("printing", "Printing", "Gear.gcode")
    );
    assert_eq!((r.percent, r.left), (Some(42), Some(4210)));
    assert_eq!((r.layer, r.total_layers), (Some(41), Some(120)));
    assert_eq!((r.speed, r.light), (Some(100), Some(true)));
    let bed = r.heater("bed").unwrap();
    assert_eq!((bed.now, bed.target), (60.2, 60.0));
    let first = r.heater("nozzle0").unwrap();
    assert_eq!((first.now, first.target), (219.0, 220.0));
    assert_eq!(r.fans[0], ("part".to_owned(), 70));
    // The CFS, and how dry it is in there.
    assert_eq!(caps.slots, Some("cfs"));
    let (name, slots) = &r.slots[0];
    assert_eq!(
        (name.as_str(), r.slots.len()),
        ("CFS Nano 1 · 35 % · 28 °C", 1)
    );
    let first = &slots[0];
    assert_eq!(
        (first.name.as_str(), first.kind.as_str(), first.remain),
        ("1A", "PLA", 64)
    );
    assert!(first.active && first.can.is_none());
    assert_eq!(first.detail, "Creality Hyper PLA");
    assert!(!slots[3].loaded && !slots[1].active && slots[1].remain == -1);
}

#[test]
fn what_it_does_not_say_is_not_drawn() {
    let mut bare = k3();
    bare.para = json!({ "state": 0, "printFileName": "" });
    bare.parts = json!({});
    let bench = bench(bare);
    let (caps, r) = bench.seen();
    assert!(caps.heaters.is_empty() && caps.fans.is_empty());
    assert!(caps.speed.is_none() && caps.light.is_none() && caps.jog.is_none());
    assert_eq!(caps.slots, None);
    assert!(r.slots.is_empty() && r.light.is_none() && r.percent.is_none());
    assert_eq!(r.state, "idle");
    for args in [
        heat("bed", 60.0),
        json!({ "action": "light", "on": true }),
        json!({ "action": "home" }),
        json!({ "action": "speed", "value": 90 }),
    ] {
        assert_eq!(
            bench.order(args).unwrap_err(),
            "This printer cannot do that from here."
        );
    }
    assert!(bench.told().is_empty());
}

#[test]
fn a_k3_s_spool_holders_and_a_k2_s_spool_are_shown() {
    let (caps, r) = bench(k3_holders()).seen();
    assert_eq!(caps.slots, Some("holders"));
    let (name, slots) = &r.slots[0];
    assert_eq!((name.as_str(), slots.len()), ("Spool holders", 4));
    assert_eq!((slots[1].name.as_str(), slots[1].loaded), ("2", true));
    assert!(!slots[2].loaded && !slots[1].active);
    let (caps, r) = bench(k2_plus()).seen();
    let names: Vec<_> = r.slots.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(
        (caps.slots, names),
        (Some("cfs"), vec!["External", "CFS 1"])
    );
}

#[test]
fn a_heater_is_set_within_its_limit() {
    let bench = bench(k2_plus());
    bench.order(heat("nozzle", 215.0)).unwrap();
    bench.order(heat("bed", 60.0)).unwrap();
    bench.order(heat("chamber", 45.0)).unwrap();
    assert_eq!(
        bench.told(),
        [
            json!({ "nozzleTempControl": 215 }),
            json!({ "bedTempControl": { "num": 0, "val": 60 } }),
            json!({ "boxTempControl": 45 }),
        ]
    );
    // Never above the filaments of its profiles, nor its own limit.
    for (heater, most) in [("nozzle", 300.0), ("bed", 110.0), ("chamber", 60.0)] {
        assert!(
            bench
                .order(heat(heater, 9000.0))
                .unwrap()
                .contains(&format!("{most} °C"))
        );
        let (_, r) = bench.seen();
        assert_eq!(r.heater(heater).unwrap().target, most);
    }
    bench.say("maxBedTemp", json!(80));
    assert!(bench.order(heat("bed", 100.0)).unwrap().contains("80 °C"));
}

#[test]
fn a_k3_s_nozzles_are_looked_at_only() {
    let bench = bench(k3());
    for args in [
        heat("nozzle0", 200.0),
        heat("nozzle", 200.0),
        heat("chamber", 40.0),
        json!({ "action": "fan", "fan": "part", "percent": 50 }),
        json!({ "action": "jog", "axis": "x", "mm": 10 }),
        json!({ "action": "extrude", "mm": 10 }),
        json!({ "action": "home", "axes": "xy" }),
        json!({ "action": "clear" }),
    ] {
        assert!(bench.order(args.clone()).is_err(), "{args}");
    }
    assert!(bench.told().is_empty());
    bench.order(heat("bed", 60.0)).unwrap();
}

#[test]
fn a_print_is_paused_resumed_and_stopped() {
    let bench = bench(printing(k3()));
    let order = |action: &str| bench.order(json!({ "action": action }));
    order("pause").unwrap();
    assert_eq!(bench.seen().1.state, "paused");
    assert!(order("home").is_err(), "not over a paused print");
    order("resume").unwrap();
    assert!(order("home").is_err());
    order("stop").unwrap();
    assert_eq!(bench.seen().1.state, "cancelled");
    assert!(order("stop").is_err(), "nothing to stop any more");
    assert_eq!(
        bench.told(),
        [
            json!({ "pause": 1 }),
            json!({ "pause": 0 }),
            json!({ "stop": 1 })
        ]
    );
}

#[test]
fn speed_and_lamp_are_told_in_its_own_words() {
    let bench = bench(printing(k3()));
    bench
        .order(json!({ "action": "speed", "value": 900 }))
        .unwrap();
    bench
        .order(json!({ "action": "light", "on": false }))
        .unwrap();
    assert_eq!(
        bench.told(),
        [json!({ "setFeedratePct": 150 }), json!({ "lightSw": 0 })]
    );
    let (_, r) = bench.seen();
    assert_eq!((r.speed, r.light), (Some(150), Some(false)));
}

#[test]
fn a_command_that_changed_nothing_is_said() {
    let bench = bench(printing(k3()));
    bench.state.lock().unwrap().ignores = vec![
        "pause",
        "stop",
        "lightSw",
        "bedTempControl",
        "setFeedratePct",
    ];
    for args in [
        json!({ "action": "pause" }),
        json!({ "action": "stop" }),
        json!({ "action": "light", "on": false }),
        json!({ "action": "speed", "value": 90 }),
        heat("bed", 70.0),
    ] {
        assert_eq!(
            bench.order(args.clone()).unwrap_err(),
            "The printer took the command, but nothing changed on it. Look at its screen.",
            "{args}"
        );
    }
}

#[test]
fn it_homes_two_axes_and_then_the_third() {
    let bench = bench(k3());
    assert!(
        bench
            .order(json!({ "action": "home" }))
            .unwrap()
            .contains("look at the printer")
    );
    assert_eq!(
        bench.told(),
        [json!({ "autohome": "X Y" }), json!({ "autohome": "Z" })]
    );
    // One that does not say that it homes is not told the next axis.
    bench.state.lock().unwrap().ignores = vec!["autohome"];
    let error = bench.order(json!({ "action": "home" })).unwrap_err();
    assert!(
        error.contains("X, Y") && error.contains("does not say"),
        "{error}"
    );
    assert_eq!(bench.told().len(), 1);
    // Nor one that goes on homing.
    bench.state.lock().unwrap().ignores.clear();
    bench.state.lock().unwrap().homes = 9999;
    let error = bench.order(json!({ "action": "home" })).unwrap_err();
    assert!(error.contains("at work"), "{error}");
    assert_eq!(
        (bench.seen().1.said.as_str(), bench.told().len()),
        ("Homing", 0)
    );
}

#[test]
fn z_is_not_homed_under_a_print_begun_meanwhile() {
    let bench = bench(k3());
    let state = bench.state.clone();
    let begins = std::thread::spawn(move || {
        for _ in 0..400 {
            let mut state = state.lock().unwrap();
            if state.homes > 0 {
                state.para["state"] = json!(1);
                state.para["printFileName"] = json!(format!("{FOLDER}/Gear.gcode"));
                return;
            }
            drop(state);
            std::thread::sleep(Duration::from_millis(2));
        }
    });
    let error = bench.order(json!({ "action": "home" })).unwrap_err();
    begins.join().unwrap();
    assert!(error.contains("Z was not homed"), "{error}");
    assert_eq!(bench.told(), [json!({ "autohome": "X Y" })]);
}

#[test]
fn errors_and_stages_are_shown() {
    let bench = bench(k3());
    bench.say("err", json!({ "errcode": 2522, "key": 831, "value": "x" }));
    let (_, r) = bench.seen();
    assert_eq!(
        (r.state.as_str(), r.message.as_str()),
        ("error", "Error code: 2522 (831)")
    );
    bench.say("err", json!({ "errcode": 0, "key": 0 }));
    bench.say("printFileName", json!("/x/Gear.gcode"));
    bench.say("withSelfTest", json!(40));
    let (_, r) = bench.seen();
    assert_eq!(
        (r.state.as_str(), r.said.as_str(), r.percent),
        ("preparing", "Calibrating", None)
    );
}

#[test]
fn hostile_answers_do_no_harm() {
    let mut odd = printing(k3());
    for (key, value) in [
        ("bedTemp0", json!("NaN")),
        ("boxTemp", json!(1e300)),
        ("modelFanPct", json!(-5e9)),
        ("caseFanPct", json!({ "a": [] })),
        ("printLeftTime", json!(1e30)),
        ("layer", json!(-3)),
        ("printProgress", json!("1e9")),
        ("curFeedratePct", json!("fast")),
        ("err", json!("no number")),
    ] {
        odd.para[key] = value;
    }
    odd.para["printFileName"] = json!("/a\u{7}/Ge\u{1b}ar.gcode");
    odd.parts["boxsInfo"]["materialBoxs"] =
        json!([7, { "id": "x", "state": 1, "type": 0, "humidity": 1e9, "materials": "none" }]);
    odd.parts["nozzleState"] =
        json!({ "nozzles": [null, { "id": 99, "temperature": 20 }, { "id": 1 }] });
    let bench1 = bench(odd);
    let (caps, r) = bench1.seen();
    assert!(caps.heaters.iter().all(|h| h.id == "chamber"));
    assert_eq!(r.file, "Gear.gcode");
    assert_eq!((r.left, r.layer), (None, None));
    assert_eq!(r.fans, [("part".to_owned(), 0), ("aux".to_owned(), 0)]);

    // No JSON, far too much of it, and a line cut off.
    for garbage in ["<html>".to_owned(), "x".repeat(3 << 20)] {
        let mut state = k3();
        state.garbage = Some(garbage);
        let begun = Instant::now();
        assert!(bench(state).page.caps().is_err());
        assert!(begun.elapsed() < Duration::from_secs(8));
    }
    let mut state = k3();
    state.para = json!({});
    state.hangs_up = true;
    assert!(bench(state).page.caps().is_err());
}

#[test]
fn its_files_are_listed_and_one_is_printed_again() {
    for older in [false, true] {
        let mut state = k2_plus();
        state.older = older;
        state.files = vec![
            "Gear.gcode".into(),
            "Gear.gcode".into(),
            "notes.txt".into(),
            String::new(),
        ];
        let bench = bench(state);
        let host = &bench.page.host;
        let files = host.files().unwrap().unwrap();
        let shown: Vec<_> = (files.iter())
            .map(|file| (file.name.as_str(), file.size, file.printable))
            .collect();
        assert_eq!(
            shown,
            [
                ("Gear.gcode", Some(123), true),
                ("notes.txt", Some(123), false)
            ]
        );
        let options = Options::default();
        let check = host.start_check("Gear.gcode", &options).unwrap();
        assert!(!check.busy && check.advice.contains("which CFS slots"));
        host.print_confirmed("Gear.gcode", &options, &check.advice)
            .unwrap();
        assert_eq!(
            bench.told(),
            [
                json!({ "opGcodeFile": format!("printprt:{FOLDER}/Gear.gcode"), "enableSelfTest": 0 })
            ]
        );
        // Never over what it prints now.
        assert!(host.start_check("Gear.gcode", &options).unwrap().busy);
        assert!(
            host.print_confirmed("Gear.gcode", &options, "")
                .unwrap_err()
                .contains("busy")
        );
        assert!(bench.told().is_empty());
    }
    // One the list does not name, and one that does not begin.
    let bench = bench(k3());
    let options = Options::default();
    let print = |name: &str| bench.page.host.print_confirmed(name, &options, "");
    assert!(
        print("Gone.gcode")
            .unwrap_err()
            .contains("where this file is")
    );
    assert!(bench.told().is_empty());
    bench.state.lock().unwrap().starts = false;
    assert!(
        print("Old bracket.gcode")
            .unwrap_err()
            .contains("does not say that it started")
    );
}

#[test]
fn a_stream_is_shown_where_one_answers() {
    let mut bench = bench(k3());
    let (caps, _) = bench.seen();
    assert!(!caps.camera_frames);
    assert!(super::unavailable(&caps, "camera").contains("WebRTC"));

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    bench.page.camera_port = listener.local_addr().unwrap().port();
    let asked = std::thread::spawn(move || {
        // The first only looks whether anything is there.
        let _ = listener.accept().unwrap();
        let (mut socket, _) = listener.accept().unwrap();
        let mut head = [0; 512];
        let got = socket.read(&mut head).unwrap();
        let _ = socket.write_all(
            b"HTTP/1.0 200 OK\r\nContent-Type: multipart/x-mixed-replace\r\n\r\n--b\r\n\r\n\xFF\xD8\xFFpicture\xFF\xD9",
        );
        std::thread::sleep(Duration::from_millis(500));
        String::from_utf8_lossy(&head[..got]).into_owned()
    });
    let caps = bench.page.caps().unwrap();
    assert!(caps.camera_frames && caps.unavailable.is_empty());
    bench.page.camera("start", &Value::Null).unwrap();
    let mut frame = Value::Null;
    for _ in 0..100 {
        frame = bench.page.camera("frame", &Value::Null).unwrap();
        if frame["picture"].is_string() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(frame["picture"].is_string(), "{frame}");
    bench.page.camera("stop", &Value::Null).unwrap();
    assert!(asked.join().unwrap().starts_with("GET /?action=stream "));
}

#[test]
fn what_it_has_no_command_for_is_not_sent() {
    let bench = bench(k3());
    let caps = bench.page.caps().unwrap();
    for command in [
        Command::Clear,
        Command::Home { xy: true },
        Command::Jog { axis: 'x', mm: 1.0 },
        Command::Extrude(10.0),
        Command::Temperature {
            heater: "nozzle0".into(),
            target: 200.0,
        },
        // A K3, even past the gate.
        Command::Temperature {
            heater: "nozzle".into(),
            target: 200.0,
        },
    ] {
        assert!(bench.page.command(&caps, &command).is_err(), "{command:?}");
    }
    assert!(bench.told().is_empty());
}
