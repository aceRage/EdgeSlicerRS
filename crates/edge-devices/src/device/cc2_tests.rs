use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use serde_json::{Value, json};

use super::*;
use crate::device::{
    cc2_link::{Status, Timing},
    cc2_mock::{Mock, Printer},
    gate,
};

fn printing() -> Value {
    json!({
        "machine_status": { "status": 2, "sub_status": 2075, "progress": 41.6, "exception_status": [] },
        "print_status": { "filename": "boat.gcode", "current_layer": 12, "total_layer": 90, "remaining_time_sec": 3720 },
        "extruder": { "temperature": 219.8, "target": 220 },
        "heater_bed": { "temperature": 60.1, "target": 60 },
        "ztemperature_sensor": { "temperature": 34 },
        "fans": { "fan": { "speed": 255.0, "rpm": 5000 }, "aux_fan": { "speed": 102 }, "box_fan": { "speed": 0 }, "heater_fan": { "speed": 100 } },
        "led": { "status": 1 },
    })
}

fn canvas() -> Value {
    json!({ "active_canvas_id": 0, "active_tray_id": 1, "auto_refill": true, "canvas_list": [{ "canvas_id": 0, "connected": 1, "tray_list": [
        { "tray_id": 0, "status": 1, "filament_type": "PLA", "filament_color": "#FF8800", "brand": "ELEGOO", "filament_name": "PLA" },
        { "tray_id": 1, "status": 2, "filament_type": "PETG", "filament_color": "#112233", "brand": "", "filament_name": "PETG" },
    ] }] })
}

fn read(status: Value) -> Reading {
    let caps = caps_of(&status);
    reading_of(
        Seen {
            status,
            canvas: Value::Null,
            spool: Value::Null,
            units: Vec::new(),
        },
        &caps,
    )
}

#[test]
fn a_status_is_read_as_the_reference_reads_it() {
    let caps = caps_of(&printing());
    assert_eq!(caps.heaters.len(), 3);
    let settable: Vec<bool> = caps.heaters.iter().map(|h| h.settable).collect();
    assert_eq!(settable, [true, true, false]);
    assert!(caps.fans.iter().all(|f| !f.settable));
    let r = read(printing());
    assert_eq!(
        (r.state.as_str(), r.file.as_str()),
        ("printing", "boat.gcode")
    );
    assert_eq!((r.percent, r.left), (Some(42), Some(3720)));
    assert_eq!((r.layer, r.total_layers), (Some(12), Some(90)));
    assert_eq!(
        r.fans,
        [
            ("part".into(), 100),
            ("aux".into(), 40),
            ("chamber".into(), 0)
        ]
    );
    let bed = r.heater("bed").unwrap();
    assert_eq!((bed.now, bed.target), (60.1, 60.0));
    assert_eq!((r.light, r.speed), (Some(true), None));
    // A printer that says less shows less.
    let bare = json!({ "machine_status": { "status": 1 }, "extruder": { "temperature": "24.5" } });
    let caps = caps_of(&bare);
    assert_eq!(
        (caps.heaters.len(), caps.fans.len(), caps.light.clone()),
        (1, 0, None)
    );
    let r = read(bare);
    assert_eq!((r.state.as_str(), r.percent, r.left), ("idle", None, None));
    assert_eq!(r.heaters[0].now, 24.5);
    // Which axes are homed, where it says so.
    let homed = |said: &str| {
        read(json!({ "machine_status": { "status": 1 }, "tool_head": { "homed_axes": said } }))
            .homed
    };
    assert_eq!(r.homed, None);
    assert_eq!(
        (homed(""), homed("xyz")),
        (Some(String::new()), Some("xyz".into()))
    );
}

#[test]
fn what_can_be_done_goes_by_the_step() {
    // status, sub-status: the state, then pause, resume, stop.
    for (status, sub, state, can) in [
        (2, 2075, "printing", [true, false, true]),
        (2, 1045, "printing", [true, false, true]),
        (2, 2501, "preparing", [false, false, true]),
        (2, 2502, "paused", [false, true, true]),
        (2, 2505, "paused", [false, true, true]),
        (2, 2401, "preparing", [false, false, true]),
        (2, 2503, "busy", [false; 3]),
        (2, 2504, "cancelled", [false; 3]),
        (2, 2077, "finished", [false; 3]),
        (1, 0, "idle", [false; 3]),
        (5, 0, "busy", [false; 3]),
        (14, 0, "error", [false; 3]),
        (99, 0, "busy", [false; 3]),
    ] {
        let mut s = printing();
        s["machine_status"]["status"] = json!(status);
        s["machine_status"]["sub_status"] = json!(sub);
        let caps = caps_of(&s);
        let r = read(s);
        assert_eq!(r.state, state, "{status} {sub}");
        let asked = [Command::Pause, Command::Resume, Command::Stop]
            .map(|mut command| gate(&mut command, &caps, &r, "Left").is_ok());
        assert_eq!(asked, can, "{status} {sub}");
        // Never the rest, whatever it does.
        for mut command in [
            Command::Fan {
                fan: "part".into(),
                percent: 10,
            },
            Command::Temperature {
                heater: "chamber".into(),
                target: 50.0,
            },
            Command::Speed(100),
            Command::Home { xy: true },
        ] {
            assert!(gate(&mut command, &caps, &r, "Left").is_err());
        }
        // The axes only with nothing going on.
        let still = matches!(state, "idle" | "finished" | "cancelled" | "error");
        for mut command in [
            Command::Home { xy: false },
            Command::Jog { axis: 'x', mm: 1.0 },
        ] {
            assert_eq!(gate(&mut command, &caps, &r, "Left").is_ok(), still);
        }
    }
    let mut s = printing();
    s["machine_status"]["sub_status"] = json!(2077);
    let r = read(s);
    assert_eq!((r.percent, r.left), (Some(100), Some(0)));
    let mut s = printing();
    s["machine_status"]["exception_status"] = json!([109, 3]);
    assert_eq!(read(s).message, "The printer reports exception 109.");
}

#[test]
fn changes_are_merged_and_five_gaps_ask_for_the_whole() {
    let mut status = Status::default();
    let change = |id: i64, result: Value| json!({ "id": id, "method": 6000, "result": result });
    // Nothing to put it into yet.
    assert!(status.change(&change(1, json!({}))));
    status.all(&printing());
    assert!(!status.change(&change(
        7,
        json!({ "extruder": { "temperature": 221 }, "machine_status": { "exception_status": [5] } })
    )));
    let whole = status.whole.clone().unwrap();
    assert_eq!(
        whole["extruder"],
        json!({ "temperature": 221, "target": 220 })
    );
    assert_eq!(whole["machine_status"]["sub_status"], 2075);
    assert_eq!(whole["machine_status"]["exception_status"], json!([5]));
    let asks: Vec<bool> = [8, 10, 12, 14, 16, 18, 20]
        .map(|id| status.change(&change(id, json!({}))))
        .to_vec();
    assert_eq!(asks, [false, false, false, false, false, true, false]);
    assert!(!status.change(&json!({ "id": 1, "method": 1002 })));
}

/// Short times, but for the wait after a failure.
fn quick() -> Timing {
    let ms = Duration::from_millis;
    Timing {
        keep: ms(700),
        beat: ms(150),
        silence: Duration::from_secs(5),
        canvas: ms(200),
        no_canvas: ms(200),
    }
}

fn device(mock: &Mock, links: &Arc<Links>, key: Option<&str>) -> Cc2 {
    let connection = Connection {
        host_type: "elegoolink".into(),
        print_host: mock.http.address(),
        apikey: key.map(str::to_owned),
        ..Connection::default()
    };
    let mut made = Cc2::new(
        &connection,
        Timeouts::default(),
        links.clone(),
        Arc::default(),
    )
    .unwrap();
    made.reach.port = mock.port;
    // Nothing of the network is asked.
    made.reach.find = 1;
    made.video_port = 1;
    made
}

fn until(printer: &Mutex<Printer>, what: impl Fn(&Printer) -> bool) {
    let end = Instant::now() + Duration::from_secs(10);
    while !what(&printer.lock().unwrap()) {
        assert!(Instant::now() < end, "it never came");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn links() -> Arc<Links> {
    let mut links = Links::default();
    links.timing = quick();
    Arc::new(links)
}

#[test]
fn one_connection_while_it_is_looked_at_and_none_after() {
    // No key: the factory's code.
    let mock = Mock::start("123456", printing());
    let links = links();
    let caps = device(&mock, &links, None).caps().unwrap();
    let left = |left: Option<u32>| {
        let end = Instant::now() + Duration::from_secs(10);
        while device(&mock, &links, None).read(&caps).unwrap().left != left {
            assert!(Instant::now() < end, "it never came");
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    left(Some(3720));
    mock.printer.lock().unwrap().changes = vec![
        json!({ "id": 1, "method": 6000, "result": { "print_status": { "remaining_time_sec": 60 } } }),
    ];
    left(Some(60));
    until(&mock.printer, |p| p.beats >= 1);
    // Nobody looks: closed, and opened again under the same id.
    until(&mock.printer, |p| p.open == 0);
    device(&mock, &links, None).read(&caps).unwrap();
    {
        let printer = mock.printer.lock().unwrap();
        assert_eq!((printer.most, printer.ids.len()), (1, 2));
        assert_eq!(printer.ids[0], printer.ids[1]);
        assert!(
            printer
                .methods
                .iter()
                .all(|m| matches!(m, 1002 | 2005 | 1061))
        );
    }
    links.end();
    until(&mock.printer, |p| p.open == 0);
}

#[test]
fn the_canvas_is_on_the_cards_while_one_is_connected() {
    let mock = Mock::start("123456", printing());
    mock.printer.lock().unwrap().canvas = canvas();
    let links = links();
    let units = || {
        device(&mock, &links, None)
            .read(&caps_of(&printing()))
            .unwrap()
            .slots
    };
    let wait = |some: bool| {
        let end = Instant::now() + Duration::from_secs(10);
        loop {
            let units = units();
            if units.is_empty() != some {
                return units;
            }
            assert!(Instant::now() < end, "it never came");
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    let units = wait(true);
    assert_eq!((units.len(), units[0].0.as_str()), (1, "CANVAS 1"));
    let slots: Vec<_> = units[0]
        .1
        .iter()
        .map(|s| (s.kind.as_str(), s.color.as_str(), s.active))
        .collect();
    assert_eq!(
        slots,
        [("PLA", "#FF8800", false), ("PETG", "#112233", true)]
    );
    // Unplugged, or a printer sold without one: no cards.
    mock.printer.lock().unwrap().canvas = Value::Null;
    wait(false);
}

/// An idle printer.
fn idle() -> Value {
    let mut status = printing();
    status["machine_status"] = json!({ "status": 1 });
    status
}

#[test]
fn what_a_slot_holds_is_set_and_shown() {
    let mock = Mock::start("123456", idle());
    mock.printer.lock().unwrap().canvas = canvas();
    let links = links();
    let device = device(&mock, &links, None);
    let caps = device.caps().unwrap();
    let slots = |some: fn(&Printer) -> bool| {
        until(&mock.printer, |p| {
            device.link.look(&device.reach);
            some(p)
        });
        let end = Instant::now() + Duration::from_secs(10);
        loop {
            let slots = device.read(&caps).unwrap().slots;
            if !slots.is_empty() {
                return slots;
            }
            assert!(Instant::now() < end, "it never came");
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    slots(|p| p.methods.contains(&2005));
    let at = json!({ "unit": 0, "slot": 0 });
    let shown = device.slot(&at).unwrap().unwrap();
    assert_eq!(
        (&shown["name"], &shown["filament"]),
        (&json!("1"), &json!("ELEGOO 0x0000"))
    );
    assert_eq!(shown["colors"], json!(["#FF8800", "#112233"]));
    let set = |filament: &str| {
        let args = json!({ "unit": 0, "slot": 0, "filament": filament, "color": "#00ff00" });
        let mut command = device.holds(&args).unwrap().unwrap();
        let reading = device.read(&caps).unwrap();
        gate(&mut command, &caps, &reading, "Mock").map(|_| command)
    };
    let command = set("Generic 0x0100").unwrap();
    device.command(&caps, &command).unwrap();
    // Shown at once, not with the next question.
    let slot = device.read(&caps).unwrap().slots[0].1[0].clone();
    assert_eq!(
        (
            slot.kind.as_str(),
            slot.color.as_str(),
            slot.detail.as_str()
        ),
        ("PETG", "#00FF00", "Generic PETG")
    );
    assert_eq!(
        mock.printer.lock().unwrap().params["filament_max_temp"],
        260
    );
    assert!(
        device
            .slot(&json!({ "unit": 0, "slot": 7 }))
            .unwrap()
            .is_err()
    );

    // The printer says no: said, and nothing is changed.
    mock.printer.lock().unwrap().takes = Some(1003);
    let why = device
        .command(&caps, &set("ELEGOO 0x0200").unwrap())
        .unwrap_err();
    assert_eq!(why, "The printer refused the request as invalid.");

    // Not while a print is on it.
    mock.printer.lock().unwrap().changes = vec![
        json!({ "id": 1, "method": 6000, "result": { "machine_status": { "status": 2, "sub_status": 2075 } } }),
    ];
    let end = Instant::now() + Duration::from_secs(10);
    while device.read(&caps).unwrap().state != "printing" {
        assert!(Instant::now() < end, "it never prints");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(set("Generic 0x0100").unwrap_err(), super::super::HOLDING);
    assert_eq!(
        device.slot(&at).unwrap().unwrap_err(),
        super::super::HOLDING
    );
}

#[test]
fn without_a_canvas_the_one_spool_is_set() {
    let mock = Mock::start("123456", idle());
    {
        let mut printer = mock.printer.lock().unwrap();
        // Unplugged: its trays are said empty.
        printer.canvas = json!({ "canvas_list": [{ "canvas_id": 0, "connected": 0, "tray_list": [{ "tray_id": 0, "filament_type": "", "filament_color": "" }] }] });
        printer.spool = json!({ "tray_id": 0, "status": 0, "filament_type": "PLA", "filament_name": "PLA", "brand": "ELEGOO",
            "filament_code": "0x0000", "filament_color": "#FFFFFF", "min_nozzle_temp": 190, "max_nozzle_temp": 230 });
    }
    let links = links();
    let device = device(&mock, &links, None);
    let caps = device.caps().unwrap();
    let end = Instant::now() + Duration::from_secs(10);
    let slots = loop {
        let slots = device.read(&caps).unwrap().slots;
        if !slots.is_empty() {
            break slots;
        }
        assert!(Instant::now() < end, "it never came");
        std::thread::sleep(Duration::from_millis(20));
    };
    assert_eq!(
        (slots.len(), slots[0].0.as_str(), slots[0].1.len()),
        (1, "Ext Spool", 1)
    );
    let args = json!({ "unit": -1, "slot": 0, "filament": "ELEGOO 0x0300", "color": "#D4B1DD" });
    // Elegoo sells no plain TPU: not on the list.
    assert!(device.holds(&args).unwrap().is_err());
    let args = json!({ "unit": -1, "slot": 0, "filament": "ELEGOO 0x0301", "color": "#D4B1DD" });
    let command = device.holds(&args).unwrap().unwrap();
    device.command(&caps, &command).unwrap();
    assert!(mock.printer.lock().unwrap().methods.contains(&1055));
    let slot = device.read(&caps).unwrap().slots[0].1[0].clone();
    assert_eq!(
        (
            slot.kind.as_str(),
            slot.detail.as_str(),
            slot.color.as_str()
        ),
        ("TPU", "ELEGOO TPU 95A", "#D4B1DD")
    );
}

#[test]
fn a_command_is_sent_once_and_its_answer_is_said() {
    let mock = Mock::start("s3cret-code", printing());
    let links = links();
    let device = device(&mock, &links, Some("s3cret-code"));
    let caps = device.caps().unwrap();
    for command in [Command::Pause, Command::Resume, Command::Stop] {
        device.read(&caps).unwrap();
        device.command(&caps, &command).unwrap();
    }
    let told = |printer: &Printer| -> Vec<i64> {
        let own = [1002, 2005, 1061];
        let told = printer.methods.iter().filter(|m| !own.contains(m));
        told.copied().collect()
    };
    assert_eq!(told(&mock.printer.lock().unwrap()), [1021, 1023, 1022]);
    let heat = |heater: &str, target| Command::Temperature {
        heater: heater.into(),
        target,
    };
    for (command, method, params) in [
        (heat("nozzle", 220.0), 1028, json!({ "extruder": 220 })),
        (heat("bed", 0.0), 1028, json!({ "heater_bed": 0 })),
        (Command::Light(false), 1029, json!({ "power": 0 })),
        (
            Command::Home { xy: false },
            1026,
            json!({ "homed_axes": "xyz" }),
        ),
        (
            Command::Jog {
                axis: 'z',
                mm: -10.0,
            },
            1027,
            json!({ "axes": "z", "distance": -10 }),
        ),
    ] {
        device.command(&caps, &command).unwrap();
        let printer = mock.printer.lock().unwrap();
        assert!(printer.methods.contains(&method));
        assert_eq!(printer.params, params);
    }
    assert!(device.command(&caps, &heat("chamber", 40.0)).is_err());
    mock.printer.lock().unwrap().takes = Some(1009);
    device.read(&caps).unwrap();
    assert_eq!(
        device.command(&caps, &Command::Pause).unwrap_err(),
        "The printer is busy and did not take the command."
    );
    // The connection breaks before the answer: said, and not sent again.
    mock.printer.lock().unwrap().takes = None;
    device.read(&caps).unwrap();
    let shared = mock.printer.clone();
    let before = told(&shared.lock().unwrap()).len();
    let cut = std::thread::spawn(move || {
        until(&shared, |p| told(p).len() > before);
        shared.lock().unwrap().cut = true;
    });
    let why = device.command(&caps, &Command::Stop).unwrap_err();
    assert!(
        why.contains("whether it took the command is not known"),
        "{why}"
    );
    cut.join().unwrap();
    until(&mock.printer, |p| {
        // The page goes on asking, so it is connected again.
        device.link.look(&device.reach);
        p.ids.len() == 2 && matches!(p.methods.last(), Some(2005 | 1061))
    });
    assert_eq!(told(&mock.printer.lock().unwrap()).len(), before + 1);
}

#[test]
fn a_refusal_is_said_without_the_code() {
    let mock = Mock::start("right", printing());
    let wrong = links();
    let why = device(&mock, &wrong, Some("wr0ng-code"))
        .caps()
        .unwrap_err();
    assert_eq!(why, "The printer refused the access code.");
    assert!(mock.printer.lock().unwrap().ids.is_empty());
    // The right one is tried at once, not after the wait.
    let from = Instant::now();
    device(&mock, &wrong, Some("right")).caps().unwrap();
    assert!(from.elapsed() < Duration::from_millis(1500));

    let full = Mock::start("right", printing());
    full.printer.lock().unwrap().register = "too many clients";
    let links = links();
    let why = device(&full, &links, Some("right")).caps().unwrap_err();
    assert!(why.starts_with("The printer has too many connections open."));
    // It still knows this app: a yes.
    full.printer.lock().unwrap().register = "already registered";
    let again = device(&full, &links, Some("right"));
    until(&full.printer, |p| {
        again.link.look(&again.reach);
        p.methods.contains(&1002)
    });
}

#[test]
fn a_firmware_without_the_address_says_its_serial_to_a_search() {
    let mock = Mock::start("right", printing());
    mock.printer.lock().unwrap().no_info = true;
    let search = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    let port = search.local_addr().unwrap().port();
    let answers = std::thread::spawn(move || {
        let mut bytes = [0; 200];
        // The first is lost: it is asked again.
        search.recv_from(&mut bytes).unwrap();
        let (length, from) = search.recv_from(&mut bytes).unwrap();
        let asked: Value = serde_json::from_slice(&bytes[..length]).unwrap();
        let said = json!({ "id": 0, "result": { "sn": super::super::cc2_mock::SERIAL } });
        search.send_to(said.to_string().as_bytes(), from).unwrap();
        asked
    });
    // Longer than the lost one is waited for.
    let mut links = Links::default();
    links.timing = Timing {
        keep: Duration::from_secs(5),
        ..quick()
    };
    let links = Arc::new(links);
    let mut device = device(&mock, &links, Some("right"));
    device.reach.find = port;
    device.caps().unwrap();
    assert_eq!(answers.join().unwrap(), json!({ "id": 0, "method": 7000 }));
}

#[test]
fn the_camera_is_read_at_its_own_address_or_where_the_printer_says() {
    use crate::hosts::mock::{Stream, Video};
    use std::sync::atomic::Ordering;
    let picture = |device: &Cc2| loop {
        match device.camera("frame", &json!({})) {
            Ok(frame) if frame["picture"].is_null() => {
                std::thread::sleep(Duration::from_millis(10));
            }
            other => return other.map(drop),
        }
    };
    let mock = Mock::start("right", printing());
    // Longer than Windows takes to refuse a connection (2 s).
    let mut links = Links::default();
    links.timing = Timing {
        keep: Duration::from_secs(10),
        ..quick()
    };
    let links = Arc::new(links);
    let stream = Stream::start(Video::Plays);
    let mut one = device(&mock, &links, Some("right"));
    one.video_port = stream.port;
    assert!(one.caps().unwrap().camera_frames);
    one.camera("start", &Value::Null).unwrap();
    picture(&one).unwrap();
    // The printer was not asked, and its one place is given back.
    assert!(!mock.printer.lock().unwrap().methods.contains(&1042));
    one.camera("stop", &Value::Null).unwrap();
    let end = Instant::now() + Duration::from_secs(10);
    while stream.open.load(Ordering::SeqCst) > 0 {
        assert!(Instant::now() < end, "it stays open");
        std::thread::sleep(Duration::from_millis(20));
    }

    // Nothing there: method 1042 says where it is.
    let two = device(&mock, &links, Some("right"));
    two.caps().unwrap();
    mock.printer.lock().unwrap().video = format!("http://127.0.0.1:{}/?action=stream", stream.port);
    two.camera("start", &Value::Null).unwrap();
    picture(&two).unwrap();
    assert!(mock.printer.lock().unwrap().methods.contains(&1042));

    // Nor there.
    let three = device(&mock, &links, Some("right"));
    three.caps().unwrap();
    mock.printer.lock().unwrap().video = String::new();
    three.camera("start", &Value::Null).unwrap();
    let why = picture(&three).unwrap_err();
    assert!(why.starts_with("Can't read the printer's camera."), "{why}");

    // One that says it has none is offered none.
    let mut status = printing();
    status["external_device"] = json!({ "camera": false });
    assert!(!caps_of(&status).camera_frames);
}
