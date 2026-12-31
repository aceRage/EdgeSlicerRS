//! Viewers of the device library's mock camera, over 127.0.0.1.

use std::{
    io::Read,
    net::{Ipv4Addr, TcpListener},
    sync::atomic::Ordering,
};

use edge_devices::hosts::mock::{Stream, Video};

use super::*;

const HERE: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);

fn at(stream: &Stream) -> Pictures {
    Pictures::Stream(Target {
        host: "127.0.0.1".into(),
        port: stream.port,
        path: "/video".into(),
    })
}

/// A phone's end and the hub's end of one connection.
fn pair() -> (TcpStream, TcpStream) {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let phone = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    phone
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    (phone, listener.accept().unwrap().0)
}

/// Reads until `count` pictures have come whole, and gives the head.
fn pictures(phone: &mut TcpStream, count: usize) -> String {
    let mut got = Vec::new();
    let mut part = [0; 4096];
    loop {
        let whole = got.windows(9).filter(|w| *w == b"--frame\r\n").count();
        if whole > count {
            let head = got.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
            return String::from_utf8_lossy(&got[..head]).into_owned();
        }
        let read = phone.read(&mut part).unwrap();
        assert!(read > 0, "it ended after {whole} pictures");
        got.extend_from_slice(&part[..read]);
    }
}

fn wait_for(what: &str, is_so: impl Fn() -> bool) {
    let since = Instant::now();
    while !is_so() {
        assert!(since.elapsed() < Duration::from_secs(10), "{what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn however_many_look_the_printer_is_asked_once_and_let_go_after_the_last() {
    let printer = Stream::start(Video::Plays);
    let cameras = Cameras::default();
    assert_eq!(cameras.state("a")["state"], "idle");
    let mut phones = Vec::new();
    for _ in 0..4 {
        let viewer = cameras
            .watch("a", HERE, Way::default(), str::to_owned, || {
                Ok(at(&printer))
            })
            .unwrap();
        let (phone, hub) = pair();
        std::thread::spawn(move || viewer.play(hub, 0));
        phones.push(phone);
    }
    for phone in &mut phones {
        let head = pictures(phone, 3);
        assert!(head.starts_with("HTTP/1.1 200 OK\r\n"), "{head}");
        assert!(head.contains("multipart/x-mixed-replace; boundary=frame"));
    }
    assert_eq!(cameras.state("a")["state"], "live");
    assert_eq!(
        printer.taken.load(Ordering::SeqCst),
        1,
        "one connection for all"
    );
    phones.truncate(1);
    pictures(&mut phones[0], 3);
    assert_eq!(printer.open.load(Ordering::SeqCst), 1);
    phones.clear();
    wait_for("the printer is let go", || {
        printer.open.load(Ordering::SeqCst) == 0
    });
    wait_for("nothing is kept", || lock(&cameras.0).is_empty());
    assert_eq!(cameras.state("a")["state"], "idle");
}

#[test]
fn a_phone_that_takes_nothing_holds_up_no_other() {
    let printer = Stream::start(Video::Plays);
    let cameras = Cameras::default();
    let mut all = Vec::new();
    for _ in 0..2 {
        let viewer = cameras
            .watch("a", HERE, Way::default(), str::to_owned, || {
                Ok(at(&printer))
            })
            .unwrap();
        let (phone, hub) = pair();
        std::thread::spawn(move || viewer.play(hub, 0));
        all.push(phone);
    }
    // The first never reads.
    pictures(&mut all[1], 10);
}

#[test]
fn a_camera_that_does_not_play_says_so() {
    let printer = Stream::start(Video::Full);
    let cameras = Cameras::default();
    let viewer = cameras
        .watch("a", HERE, Way::default(), str::to_owned, || {
            Ok(at(&printer))
        })
        .unwrap();
    let (mut phone, hub) = pair();
    std::thread::spawn(move || viewer.play(hub, 0));
    let mut said = String::new();
    phone.read_to_string(&mut said).unwrap();
    assert!(
        said.starts_with("HTTP/1.1 503 ") && said.contains("X-Elegoo-Camera: failed"),
        "{said}"
    );
    assert!(said.contains("\"state\":\"failed\""));
    // Not a second connection for one that cannot be had at all.
    assert!(
        cameras
            .watch("b", HERE, Way::default(), str::to_owned, || Err(
                "no such printer".into()
            ))
            .is_err()
    );
    assert!(!lock(&cameras.0).contains_key("b"));
}

#[test]
fn a_wall_of_phones_can_ask_for_fewer_pictures() {
    let printer = Stream::start(Video::Plays);
    let cameras = Cameras::default();
    let viewer = cameras
        .watch("a", HERE, Way::default(), str::to_owned, || {
            Ok(at(&printer))
        })
        .unwrap();
    let (mut phone, hub) = pair();
    std::thread::spawn(move || viewer.play(hub, 5));
    let since = Instant::now();
    pictures(&mut phone, 3);
    assert!(
        since.elapsed() >= Duration::from_millis(550),
        "{:?}",
        since.elapsed()
    );
}

#[test]
fn only_a_stream_of_the_printers_own_is_opened() {
    let caps = Caps {
        camera: true,
        ..Caps::default()
    };
    let of = |url: &str| {
        let reading = Reading {
            camera: Some(url.into()),
            ..Reading::default()
        };
        kind(&caps, &reading, "192.0.2.7", "")
    };
    assert_eq!(of("http://192.0.2.7:8080/?action=stream"), Some("p1"));
    assert_eq!(of("http://192.0.2.8/webcam"), None);
    assert_eq!(of("https://192.0.2.7/webcam"), None);
    let frames = |family| Caps {
        // As a U1 has it: frames, and no webcam of its own listed.
        camera_frames: true,
        family,
        ..Caps::default()
    };
    assert_eq!(
        kind(&frames("elegoo"), &Reading::default(), "", ""),
        Some("elegoo")
    );
    assert_eq!(kind(&frames("u1"), &Reading::default(), "", ""), Some("p1"));
    assert_eq!(kind(&Caps::default(), &Reading::default(), "", ""), None);
}

#[test]
fn one_address_does_not_take_all_the_places() {
    let printer = Stream::start(Video::Plays);
    let cameras = Cameras::default();
    let watch = |from: IpAddr| {
        cameras.watch("a", from, Way::default(), str::to_owned, || {
            Ok(at(&printer))
        })
    };
    let mut phone: Vec<Viewer> = (0..FROM_ONE).map(|_| watch(HERE).unwrap()).collect();
    assert!(watch(HERE).is_err());
    let other = watch(IpAddr::from([10, 0, 0, 2])).unwrap();
    // One that leaves makes room for its own address alone.
    drop(other);
    assert!(watch(HERE).is_err());
    phone.pop();
    assert!(watch(HERE).is_ok());
}
