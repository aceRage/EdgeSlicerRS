//! A Centauri Carbon's camera against printers that are not there.

use std::sync::atomic::Ordering;

use super::*;
use crate::hosts::{
    Connection, Timeouts,
    mock::{Socket, Stream, Video, jpeg},
};

fn quick() -> Times {
    Times {
        connect: Duration::from_secs(2),
        stall: Duration::from_secs(1),
        grace: Duration::from_millis(100),
        unseen: Duration::from_secs(1),
        first: Duration::from_secs(5),
        next: Duration::from_secs(3),
    }
}

/// A link to the mock's websocket and stream.
fn link(control: u16, video: u16) -> ElegooLink {
    let connection = Connection {
        host_type: "elegoolink".into(),
        print_host: "127.0.0.1".into(),
        printer_model: "Elegoo Centauri Carbon".into(),
        ..Connection::default()
    };
    let mut link = ElegooLink::new(&connection, Timeouts::default()).unwrap();
    link.ws_port = control;
    link.video_port = video;
    link
}

/// Command 386 answered with `ack` and `url`; `enabled` is set by then.
fn control(ack: i64, url: String, stream: &Stream) -> Socket {
    let enabled = stream.enabled.clone();
    Socket::start(Box::new(move |message, _| {
        assert_eq!(message["Data"]["Cmd"], 386);
        assert_eq!(message["Data"]["Data"], json!({ "Enable": 1 }));
        enabled.store(true, Ordering::SeqCst);
        Some(json!({ "Data": { "Cmd": 386, "Data": { "Ack": ack, "VideoUrl": url } } }))
    }))
}

/// The first picture, or why there is none.
fn first(relays: &Relays) -> Result<Value, String> {
    loop {
        let frame = relays.frame("127.0.0.1", None)?;
        if !frame["picture"].is_null() {
            return Ok(frame);
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn until(what: &str, so: impl Fn() -> bool) {
    let began = Instant::now();
    while !so() {
        assert!(began.elapsed() < Duration::from_secs(5), "{what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn one_connection_serves_all_who_look_and_ends_after_them() {
    let stream = Stream::start(Video::Plays);
    let relays = Arc::new(Relays::with(quick()));
    // No websocket is there: the address alone is enough.
    let started = relays.start(link(1, stream.port));
    assert_eq!(started["kind"], "mjpeg");
    let frame = first(&relays).unwrap();
    let mut whole = jpeg(frame["seq"].as_u64().unwrap());
    whole.extend([0xFF, 0xD9]);
    assert_eq!(
        frame["picture"],
        format!("data:image/jpeg;base64,{}", base64(&whole))
    );
    // A second one, and one that goes and comes back at once.
    relays.start(link(1, stream.port));
    relays.stop("127.0.0.1");
    relays.start(link(1, stream.port));
    std::thread::sleep(Duration::from_millis(400));
    first(&relays).unwrap();
    assert_eq!(stream.taken.load(Ordering::SeqCst), 1);
    relays.stop("127.0.0.1");
    until("the connection is closed", || {
        stream.open.load(Ordering::SeqCst) == 0
    });
    // A page that went away without a word.
    relays.start(link(1, stream.port));
    first(&relays).unwrap();
    until("nobody asks any more", || {
        stream.open.load(Ordering::SeqCst) == 0
    });
    assert_eq!(stream.taken.load(Ordering::SeqCst), 2);
}

#[test]
fn a_stream_that_breaks_off_is_asked_for_twice_more() {
    let stream = Stream::start(Video::Breaks);
    let relays = Arc::new(Relays::with(quick()));
    relays.start(link(1, stream.port));
    // Three connections of three pictures each: two tries after the first.
    until("it broke off three times", || {
        stream.taken.load(Ordering::SeqCst) == 3
    });
    until("it is given up", || {
        relays.frame("127.0.0.1", Some(9)).is_err()
    });
    assert_eq!(stream.taken.load(Ordering::SeqCst), 3);
    assert_eq!(
        relays.frame("127.0.0.1", None).unwrap_err(),
        "The camera is not running."
    );
}

#[test]
fn command_386_is_sent_only_when_the_address_gives_nothing() {
    let stream = Stream::start(Video::Enabled);
    let socket = control(0, format!("127.0.0.1:{}/live", stream.port), &stream);
    let relays = Arc::new(Relays::with(quick()));
    relays.start(link(socket.port, stream.port));
    first(&relays).unwrap();
    assert_eq!(socket.got().len(), 1);
    relays.end();
    until("the app ended", || stream.open.load(Ordering::SeqCst) == 0);

    for (ack, said) in [
        (1, "Camera busy: too many viewers (Elegoo allows 4)."),
        (2, "This printer reports no camera."),
        (3, "Can't read the printer's camera."),
    ] {
        let stream = Stream::start(Video::Enabled);
        let socket = control(ack, String::new(), &stream);
        relays.start(link(socket.port, stream.port));
        assert!(first(&relays).unwrap_err().starts_with(said));
    }
    // Full already at the address: the printer is not asked more.
    let stream = Stream::start(Video::Full);
    let socket = control(0, String::new(), &stream);
    relays.start(link(socket.port, stream.port));
    assert!(first(&relays).unwrap_err().starts_with("Camera busy"));
    assert!(socket.got().is_empty());
}

#[test]
fn a_stream_is_taken_on_the_printers_own_host_alone() {
    let at = |port, path: &str| {
        Some(Target {
            host: "printer.test".into(),
            port,
            path: path.into(),
        })
    };
    let of = |said| target_of(said, "printer.test");
    assert_eq!(of("printer.test:3031/video"), at(3031, "/video"));
    assert_eq!(of("http://PRINTER.test/video"), at(80, "/video"));
    assert_eq!(of("0.0.0.0:3031"), at(3031, "/"));
    assert_eq!(of("127.0.0.1:3031/video"), at(3031, "/video"));
    for not in [
        "",
        "other.test:3031/video",
        "https://printer.test/video",
        "rtsp://printer.test/video",
        "printer.test@other.test/video",
        "printer.test:0/video",
        "printer.test:70000/video",
        "printer.test:/video",
        "printer.test:3031/a b",
        "printer.test:3031/a\r\nX: y",
    ] {
        assert_eq!(of(not), None, "{not}");
    }
}

#[test]
fn pictures_are_cut_out_of_whatever_stands_between() {
    let mut splitter = Splitter::default();
    let one = [&jpeg(7)[..], &[0xFF, 0xD9]].concat();
    let stream = [b"--x\r\n\r\n", &one[..], b"\r\n--x\r\n", &one[..]].concat();
    let mut out = Vec::new();
    for byte in stream {
        splitter.feed(&[byte]);
        out.extend(splitter.next());
    }
    assert_eq!(out, [one.clone(), one]);
}
