//! The browser's way back, asked as a browser asks.

use std::sync::{Arc, Mutex};

use super::*;

/// A listener whose ticket "T-good" signs in, and the tickets looked at.
fn listening() -> (Callback, Arc<Mutex<Vec<String>>>) {
    let looked: Arc<Mutex<Vec<String>>> = Arc::default();
    let seen = looked.clone();
    let callback = Callback::start(0, move |ticket| {
        // As long as a cloud may take: a second request comes meanwhile.
        std::thread::sleep(Duration::from_millis(100));
        seen.lock().unwrap().push(ticket.to_owned());
        ticket == "T-good"
    })
    .unwrap();
    (callback, looked)
}

fn ask_as(port: u16, first: &str, host: &str) -> String {
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
    write!(
        stream,
        "{first} HTTP/1.1\r\nAccept: */*\r\nHost: {host}\r\n\r\n"
    )
    .unwrap();
    let mut said = String::new();
    stream.read_to_string(&mut said).unwrap();
    said
}

fn ask(port: u16, target: &str) -> String {
    ask_as(port, &format!("GET {target}"), &format!("localhost:{port}"))
}

#[test]
fn a_ticket_is_taken_once_however_often_it_comes() {
    let (callback, looked) = listening();
    let port = callback.port();
    callback.arm();
    // A connection opened ahead, on which nothing is asked, holds nobody up.
    let _ahead = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
    let there = "/?ticket=T-good&redirect_url=https%3A%2F%2Fbambulab.com%2F";
    let both: Vec<_> = (0..2)
        .map(|_| std::thread::spawn(move || ask(port, there)))
        .collect();
    for said in both {
        let said = said.join().unwrap();
        assert!(said.starts_with("HTTP/1.1 200 OK\r\n"), "{said}");
        assert!(said.contains("Signed in to Bambu Lab") && !said.contains("T-good"));
        assert!(said.contains("Referrer-Policy: no-referrer"));
    }
    callback.done();
    assert!(!callback.waiting());
    // Once more, afterwards: the same answer. Another one is not taken.
    assert!(ask(port, there).contains("Signed in to Bambu Lab"));
    assert!(ask(port, "/?ticket=T-other").starts_with("HTTP/1.1 404"));
    assert_eq!(*looked.lock().unwrap(), ["T-good"]);
}

#[test]
fn a_refused_ticket_is_said_and_another_may_follow() {
    let (callback, looked) = listening();
    callback.arm();
    assert!(ask(callback.port(), "/?ticket=T-bad").contains("did not complete"));
    assert!(callback.waiting());
    assert!(ask(callback.port(), "/cb?a=1&ticket=T-good").contains("Signed in to Bambu Lab"));
    assert_eq!(*looked.lock().unwrap(), ["T-bad", "T-good"]);
}

#[test]
fn nothing_is_taken_before_somebody_was_sent_to_the_browser() {
    let (callback, looked) = listening();
    assert!(!callback.waiting());
    assert!(ask(callback.port(), "/?ticket=T-good").starts_with("HTTP/1.1 404"));
    assert!(looked.lock().unwrap().is_empty());
}

#[test]
fn what_is_no_sign_in_is_not_looked_at() {
    let (callback, looked) = listening();
    let port = callback.port();
    callback.arm();
    for target in [
        "/favicon.ico",
        "/",
        "/?myticket=x",
        "/ticket=x",
        "/?ticket=",
        "/?ticket=a%20b",
    ] {
        assert!(ask(port, target).starts_with("HTTP/1.1 404"), "{target}");
    }
    let here = format!("localhost:{port}");
    assert!(ask_as(port, "POST /?ticket=T-good", &here).starts_with("HTTP/1.1 404"));
    assert!(ask_as(port, "GET /?ticket=T-good", "elsewhere.example").starts_with("HTTP/1.1 404"));
    assert!(looked.lock().unwrap().is_empty());
}

#[test]
fn a_port_that_is_taken_is_not_needed_and_a_dropped_one_is_closed() {
    let (first, _) = listening();
    let second = Callback::start(first.port(), |_| true).unwrap();
    assert_ne!(first.port(), second.port());
    let port = first.port();
    drop(first);
    // Looked at for a while: a process another test starts at this moment
    // holds a copy of the socket until it runs its program, and another
    // test's listener may be given the port that is free again.
    let until = Instant::now() + Duration::from_secs(20);
    while TcpStream::connect((Ipv4Addr::LOCALHOST, port)).is_ok() {
        assert!(Instant::now() < until, "still open");
        std::thread::sleep(Duration::from_millis(20));
    }
}
