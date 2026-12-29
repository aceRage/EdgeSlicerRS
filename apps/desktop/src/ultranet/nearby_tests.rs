//! Announcements as a printer sends them, to a port on this machine.

use super::*;

pub fn announcement(serial: &str, ip: &str, name: &str, connect: &str, bind: &str) -> String {
    format!(
        "NOTIFY * HTTP/1.1\r\nHOST: 239.255.255.250:1900\r\nServer: UPnP/1.0\r\nLocation: {ip}\r\nNT: urn:bambulab-com:device:3dprinter:1\r\nUSN: {serial}\r\nDevModel.bambu.com: C12\r\nDevName.bambu.com: {name}\r\nDevSignal.bambu.com: -44\r\nDevConnect.bambu.com: {connect}\r\nDevBind.bambu.com: {bind}\r\n\r\n"
    )
}

const AT: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 168, 1, 20));

fn heard(text: &str) -> Option<Nearby> {
    read(text.as_bytes(), AT)
}

#[test]
fn an_announcement_is_read() {
    let one = heard(&announcement(
        "01P09C470100142",
        "192.168.1.20",
        "Shop P1S",
        "lan",
        "free",
    ));
    assert_eq!(
        one,
        Some(Nearby {
            dev_id: "01P09C470100142".into(),
            name: "Shop P1S".into(),
            ip: "192.168.1.20".into(),
            model: "C12".into(),
            lan: true,
            free: true,
        })
    );
    // No name, an address written as a page's, the first X1's model.
    let bare = "NOTIFY * HTTP/1.1\r\nlocation: http://192.168.1.20/\r\nusn: 00M09A350100777\r\ndevmodel.bambu.com: 3DPrinter-X1-Carbon\r\n\r\n";
    let one = heard(bare).unwrap();
    assert_eq!(
        (one.name.as_str(), one.model.as_str()),
        ("00M09A350100777", "BL-P001")
    );
    assert!(one.lan && one.free);
}

#[test]
fn what_is_none_or_names_another_address_is_not_taken() {
    let ok = announcement("01P09C470100142", "192.168.1.20", "P", "lan", "free");
    for (from, to) in [
        ("NOTIFY * ", "M-SEARCH * "),
        ("USN: 01P09C470100142", "USN: ../etc/x"),
        ("USN: 01P09C470100142\r\n", ""),
        // Another's address, one outside, none.
        ("192.168.1.20", "192.168.1.66"),
        ("192.168.1.20", "a.example"),
    ] {
        assert_eq!(heard(&ok.replace(from, to)), None, "{to}");
    }
    let outside = announcement("01P09C470100142", "8.8.8.8", "P", "lan", "free");
    assert_eq!(read(outside.as_bytes(), "8.8.8.8".parse().unwrap()), None);
    assert_eq!(read(&[0xff; 40], AT), None);
}

#[test]
fn other_device_lists_what_the_reference_lists() {
    // Its mode, bound to somebody; listed signed out, signed in.
    for (connect, bind, out, signed_in) in [
        ("lan", "free", true, true),
        ("lan", "occupied", false, false),
        ("farm", "occupied", true, true),
        ("cloud", "free", true, true),
        ("cloud", "occupied", true, false),
    ] {
        let one = heard(&announcement(
            "01P09C470100142",
            "192.168.1.20",
            "P",
            connect,
            bind,
        ))
        .unwrap();
        assert_eq!(
            (one.listed(false), one.listed(true)),
            (out, signed_in),
            "{connect} {bind}"
        );
    }
}

#[test]
fn a_printer_that_announces_itself_is_listed_with_its_last_address() {
    let free = UdpSocket::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let listener = Listener::new(Place::Here(free));
    assert!(listener.printers().is_empty());
    let printer = UdpSocket::bind("127.0.0.1:0").unwrap();
    for (serial, name) in [("01P09C470100142", "b"), ("00M09A350100777", "A")] {
        let said = announcement(serial, "127.0.0.1", name, "lan", "free");
        printer
            .send_to(said.as_bytes(), ("127.0.0.1", free))
            .unwrap();
    }
    let until = Instant::now() + Duration::from_secs(5);
    while listener.printers().len() < 2 && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(10));
    }
    let names: Vec<_> = listener
        .printers()
        .into_iter()
        .map(|one| one.name)
        .collect();
    assert_eq!(names, ["A", "b"]);
    assert_eq!(
        listener.address("01P09C470100142").as_deref(),
        Some("127.0.0.1")
    );
    assert_eq!(listener.address("x"), None);
}

#[test]
fn a_test_build_listens_nowhere() {
    assert_eq!(Place::found(), Place::Nowhere);
    let listener = Listener::new(Place::Nowhere);
    assert!(listener.printers().is_empty() && !listener.started.load(Ordering::SeqCst));
}
