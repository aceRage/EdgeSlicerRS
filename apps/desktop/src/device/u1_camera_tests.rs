//! The U1's camera with its waits made short, against a stand-in on
//! 127.0.0.1.

use super::*;
use crate::hosts::{
    Connection, Timeouts,
    mock::{Camera, Printer, U1Setup, U1State, u1},
};

fn quick() -> Times {
    Times {
        unseen: Duration::from_millis(400),
        renew: Duration::from_secs(60),
        retry: Duration::from_millis(100),
        patience: Duration::from_millis(300),
        still: Duration::from_millis(300),
    }
}

struct Stand {
    http: Http,
    monitors: Arc<Monitors>,
    state: Arc<Mutex<U1State>>,
    _printer: Printer,
}

fn stand(camera: Camera, times: Times) -> Stand {
    let (printer, state) = u1(U1Setup {
        camera,
        ..U1Setup::default()
    });
    let connection = Connection {
        print_host: printer.address(),
        ..Connection::default()
    };
    Stand {
        http: Http::new(&connection, Timeouts::default()).unwrap(),
        monitors: Arc::new(Monitors::with(times)),
        state,
        _printer: printer,
    }
}

impl Stand {
    fn calls(&self, method: &str) -> usize {
        let state = lock(&self.state);
        state.camera_calls.iter().filter(|c| c.0 == method).count()
    }

    /// Asks for pictures until `done`, or what a picture failed with.
    fn watch(&self, mut done: impl FnMut(&Self) -> bool) -> Option<String> {
        let until = Instant::now() + Duration::from_secs(10);
        while !done(self) {
            assert!(Instant::now() < until, "waited too long");
            if let Err(why) = self.monitors.frame(&self.http) {
                return Some(why);
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        None
    }
}

const START: &str = "camera.start_monitor";
const STOP: &str = "camera.stop_monitor";

#[test]
fn a_camera_nobody_looks_at_is_stopped_whatever_became_of_the_page() {
    let stand = stand(Camera::Live, quick());
    stand.monitors.start(&stand.http).unwrap();
    // Looked at for longer than it may go unseen: it goes on.
    let since = Instant::now();
    let lost = stand.watch(|_| since.elapsed() > Duration::from_millis(900));
    assert_eq!((lost, stand.calls(STOP)), (None, 0));
    // Then no more: it is stopped once.
    let until = Instant::now() + Duration::from_secs(10);
    while stand.calls(STOP) == 0 {
        assert!(Instant::now() < until, "never stopped");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(!lock(&stand.state).monitor);
    assert!(stand.monitors.frame(&stand.http).is_err());
    assert_eq!((stand.calls(START), stand.calls(STOP)), (1, 1));
}

#[test]
fn a_camera_looked_at_is_asked_for_again_before_the_printer_ends_it() {
    let stand = stand(
        Camera::Live,
        Times {
            renew: Duration::from_millis(200),
            ..quick()
        },
    );
    stand.monitors.start(&stand.http).unwrap();
    assert_eq!(stand.watch(|stand| stand.calls(START) >= 3), None);
    stand.monitors.stop(&stand.http).unwrap();
    assert!(!lock(&stand.state).monitor);
}

#[test]
fn a_camera_without_a_live_picture_is_stopped_and_says_so() {
    for (camera, why) in [
        (
            Camera::Missing,
            "The printer's camera sent no picture (HTTP 404).",
        ),
        (Camera::NoPicture, "The printer's camera sent no picture."),
        (Camera::Still, "The printer's camera sends no new picture."),
    ] {
        let stand = stand(camera, quick());
        stand.monitors.start(&stand.http).unwrap();
        assert_eq!(stand.watch(|_| false).as_deref(), Some(why), "{camera:?}");
        assert_eq!(stand.calls(STOP), 1, "{camera:?}");
        // "Try again" starts it anew.
        stand.monitors.start(&stand.http).unwrap();
        assert_eq!(stand.calls(START), 2);
    }
}

#[test]
fn only_a_picture_on_the_printer_itself_is_fetched() {
    assert_eq!(
        picture_path("/files/camera/monitor.jpg").unwrap(),
        "server/files/camera/monitor.jpg"
    );
    for url in [
        "",
        "http://192.0.2.1/monitor.jpg",
        "/../secrets",
        "/files/a?b=c",
        "files/camera/monitor.jpg",
        "/files/camera/monitor.jpg.enc",
    ] {
        assert!(picture_path(url).is_err(), "{url}");
    }
}

// ---- through the account ----

/// A U1 reached through its account: what it answers, and what it was
/// asked.
struct Far {
    serial: &'static str,
    answer: Value,
    asked: Mutex<Vec<(String, Value)>>,
}

impl crate::hosts::over_rpc::Way for Far {
    fn ask(&self, method: &str, params: &Value, _: Duration) -> Result<Value, Failure> {
        lock(&self.asked).push((method.into(), params.clone()));
        Ok(self.answer.clone())
    }

    fn serial(&self) -> &str {
        self.serial
    }
}

#[test]
fn each_printer_of_the_account_has_a_camera_of_its_own() {
    let far = |serial| {
        Arc::new(Far {
            serial,
            answer: json!({
                "state": "success", "url": "https://pictures.invalid/monitor.jpg.enc",
                "pw": "word", "salt": "00ff", "iterations": 10,
            }),
            asked: Mutex::default(),
        })
    };
    let (one, two) = (far("SN0001"), far("SN0002"));
    let over = |far: &Arc<Far>| Http::over(far.clone(), crate::hosts::Timeouts::default());
    let monitors = Arc::new(Monitors::with(Times::default()));
    monitors.start(&over(&one)).unwrap();
    monitors.start(&over(&two)).unwrap();
    // The first is stopped, not the one started last.
    let stops = |far: &Arc<Far>| {
        let asked = lock(&far.asked);
        asked.iter().filter(|(method, _)| method == STOP).count()
    };
    monitors.stop(&over(&one)).unwrap();
    assert_eq!((stops(&one), stops(&two)), (1, 0));
    monitors.end_far();
    assert_eq!((stops(&one), stops(&two)), (1, 1));
    // What needs an address is refused.
    let http = over(&one);
    assert!(http.get_bytes("server/files/x.png", 10).is_err());
    let refused = |answer: Result<_, String>| answer.err().unwrap();
    assert_eq!(
        refused(http.delete("server/files/gcodes/x")),
        refused(http.get("server/webcams/list"))
    );
}

#[test]
fn a_picture_of_the_accounts_side_is_opened() {
    let mut answer = json!({
        "state": "success", "url": "https://pictures.example.com/monitor.jpg.enc",
        "pw": "word", "salt": "00ff", "iterations": 10,
    });
    let sealed = Sealed::read(&answer, "SN0001").unwrap();
    let count = Mutex::new(0u8);
    let (listener, stop) = (
        std::net::TcpListener::bind("127.0.0.1:0").unwrap(),
        Arc::new(std::sync::atomic::AtomicBool::new(false)),
    );
    answer["url"] = json!(format!(
        "http://{}/monitor.jpg.enc?sign=abc",
        listener.local_addr().unwrap()
    ));
    let heads: Arc<Mutex<Vec<String>>> = Arc::default();
    let (noted, over) = (heads.clone(), stop.clone());
    std::thread::spawn(move || {
        use std::io::{Read, Write};
        for socket in listener.incoming() {
            if over.load(std::sync::atomic::Ordering::Relaxed) {
                return;
            }
            let mut socket = socket.unwrap();
            let (mut head, mut byte) = (Vec::new(), [0]);
            while !head.ends_with(b"\r\n\r\n") && socket.read(&mut byte).is_ok_and(|n| n == 1) {
                head.push(byte[0]);
            }
            lock(&noted).push(String::from_utf8(head).unwrap());
            let mut count = lock(&count);
            *count += 1;
            let body = super::super::sealed::tests::seal(&[0xFF, 0xD8, 0xFF, *count], &sealed);
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            socket
                .write_all(&[head.as_bytes(), &body].concat())
                .unwrap();
        }
    });
    let far = Arc::new(Far {
        serial: "SN0001",
        answer,
        asked: Mutex::default(),
    });
    let http = Http::over(far.clone(), crate::hosts::Timeouts::default());
    let monitors = Arc::new(Monitors::with(Times::default()));
    let started = monitors.start(&http).unwrap();
    assert_eq!(started["pace"], PACE_FAR);
    // No word of how to open it goes to the page.
    assert!(!started.to_string().contains("word"));
    for seq in 1..3 {
        let frame = monitors.frame(&http).unwrap();
        assert_eq!(frame["seq"], seq);
        let picture = frame["picture"].as_str().unwrap();
        assert!(
            picture.starts_with("data:image/jpeg;base64,/9j/"),
            "{picture}"
        );
    }
    // Its address as it was signed, and nothing of the account with it.
    let head = lock(&heads)[0].to_lowercase();
    assert!(
        head.starts_with("get /monitor.jpg.enc?sign=abc http"),
        "{head}"
    );
    assert!(!head.contains("authorization"), "{head}");
    monitors.end_far();
    assert!(monitors.frame(&http).is_err());
    let asked = lock(&far.asked).clone();
    assert_eq!(asked[0].1["domain"], "wan");
    assert_eq!(asked[1], (STOP.to_owned(), json!({ "domain": "wan" })));
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
}

#[test]
fn a_picture_without_a_word_to_open_it_is_refused() {
    let far = Arc::new(Far {
        serial: "SN0001",
        answer: json!({ "state": "success", "url": "https://pictures.example.com/monitor.jpg.enc" }),
        asked: Mutex::default(),
    });
    let http = Http::over(far.clone(), crate::hosts::Timeouts::default());
    let monitors = Arc::new(Monitors::with(Times::default()));
    let said = monitors.start(&http).unwrap_err();
    assert!(said.contains("older firmware"), "{said}");
    // The camera it started is not left running.
    assert_eq!(lock(&far.asked).last().unwrap().0, STOP);
}
