//! The listener phones connect to: one thread that waits for them, and one
//! for each connection while it lasts (RemoteHub.cpp `serve`). An answer
//! ends its connection, so only a camera's viewer keeps a thread.

use std::{
    collections::HashMap,
    net::{IpAddr, Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

use edge_devices::test_mode;

use crate::http::{self, Answer, Refusal, Request};

/// What `start` listens on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ports {
    /// The hub's own, 13640 to 13659 (RemoteHub.cpp `HUB_PORT`), which the
    /// apps look for: the first that is free.
    Usual,
    /// One the system picks.
    Any,
    Exactly(u16),
}

/// Who can connect at all.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Reach {
    /// Every device on this computer's networks.
    Network,
    /// This computer alone.
    Here,
}

const FIRST: u16 = 13640;
const LAST: u16 = 13659;

/// The connections open at once, in all and from one address: a phone has
/// a handful, a camera wall some more.
const MOST: usize = 96;
const FROM_ONE: usize = 32;
/// A connection's thread does little that is deep; memory is only taken as
/// it is touched.
const STACK: usize = 256 * 1024;
/// A refused request that still comes is read for no longer than this.
const DRAIN: Duration = Duration::from_secs(1);

/// What a request comes to.
pub enum Reply {
    Answer(Answer),
    /// The connection itself, for what goes on: a camera's pictures.
    Stream(Box<dyn FnOnce(TcpStream) + Send>),
}

impl From<Answer> for Reply {
    fn from(answer: Answer) -> Self {
        Self::Answer(answer)
    }
}

/// What the listener serves.
pub trait Serve: Send + Sync + 'static {
    /// How long a request's body may be.
    fn body_limit(&self, request: &Request) -> usize;
    /// Whether whoever asks showed what lets them in: such a connection
    /// does not give way to others.
    fn knows(&self, request: &Request) -> bool;
    /// Whether a program on this computer sent it on for somebody
    /// elsewhere: such connections can be ended by themselves.
    fn is_sent_on(&self, _: &Request) -> bool {
        false
    }
    fn answer(&self, request: &Request, body: &[u8]) -> Reply;
}

#[derive(Default)]
struct Open {
    connections: HashMap<u64, Held>,
}

struct Held {
    stream: TcpStream,
    ip: IpAddr,
    /// It showed what lets it in ([`Serve::knows`]).
    known: bool,
    /// It comes from outside ([`Serve::is_sent_on`]).
    sent_on: bool,
}

impl Open {
    /// Room for one more of `ip`: where there is none, the oldest that has
    /// shown nothing yet is ended. False when there is none such.
    fn room(&mut self, ip: IpAddr) -> bool {
        let mine = self.connections.values().filter(|c| c.ip == ip).count();
        let of_mine = mine >= FROM_ONE;
        if !of_mine && self.connections.len() < MOST {
            return true;
        }
        let oldest = (self.connections.iter())
            .filter(|(_, held)| !held.known && (!of_mine || held.ip == ip))
            .map(|(id, _)| *id)
            .min();
        let Some(held) = oldest.and_then(|id| self.connections.remove(&id)) else {
            return false;
        };
        let _ = held.stream.shutdown(Shutdown::Both);
        true
    }
}

/// A listener at work. Dropping it closes it and every connection of it.
pub struct Listening {
    pub port: u16,
    stop: Arc<AtomicBool>,
    open: Arc<Mutex<Open>>,
    waits: Option<JoinHandle<()>>,
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether something on this computer answers on `port` already. Asked
/// before each port is taken: some systems let a second listener take every
/// address of a port whose loopback address is another program's.
fn answers(port: u16) -> bool {
    let there = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    TcpStream::connect_timeout(&there, Duration::from_millis(300)).is_ok()
}

fn bind(ports: Ports, reach: Reach, before: Option<u16>) -> Result<TcpListener, String> {
    // Nor does a copy of the app that an agent drives.
    if reach == Reach::Network && test_mode::refuse("opening the Mobile Hub to the network") {
        return Err(test_mode::refusal("opening the Mobile Hub to the network"));
    }
    // A build for tests never opens a door to the network, nor one the hub
    // of the person at this computer may be behind.
    if edge_devices::MOCKED {
        let usual = |port: &u16| (FIRST..=LAST).contains(port);
        if reach == Reach::Network
            || ports == Ports::Usual
            || matches!(&ports, Ports::Exactly(p) if usual(p))
        {
            return Err(
                "A test's hub listens on this computer alone, on a port of its own.".into(),
            );
        }
    }
    let address = match reach {
        Reach::Network => Ipv4Addr::UNSPECIFIED,
        Reach::Here => Ipv4Addr::LOCALHOST,
    };
    let take = |port: u16| TcpListener::bind((address, port));
    match ports {
        Ports::Any => take(0).map_err(|error| error.to_string()),
        Ports::Exactly(port) if answers(port) => Err(format!("Port {port} is taken.")),
        Ports::Exactly(port) => take(port).map_err(|error| format!("Port {port}: {error}")),
        // The one it had: phones know it.
        Ports::Usual => before
            .filter(|port| (FIRST..=LAST).contains(port))
            .into_iter()
            .chain(FIRST..=LAST)
            .filter(|port| !answers(*port))
            .find_map(|port| take(port).ok())
            .ok_or_else(|| format!("None of the ports {FIRST} to {LAST} is free.")),
    }
}

/// An address the hub speaks to: this computer's own and those of private
/// networks (`is_private_v4`). Nobody on the internet is one, even where a
/// router lets them through.
fn is_near(ip: IpAddr) -> bool {
    ip.to_canonical().is_loopback() || crate::pairing::is_private(ip)
}

pub fn start(
    ports: Ports,
    reach: Reach,
    before: Option<u16>,
    serve: Arc<dyn Serve>,
) -> Result<Listening, String> {
    let listener = bind(ports, reach, before)?;
    let port = (listener.local_addr())
        .map_err(|error| error.to_string())?
        .port();
    let stop = Arc::new(AtomicBool::new(false));
    let open = Arc::new(Mutex::new(Open::default()));
    let waits = {
        let (stop, open) = (stop.clone(), open.clone());
        std::thread::Builder::new()
            .name("hub".into())
            .stack_size(STACK)
            .spawn(move || wait(&listener, &stop, &open, &serve))
            .map_err(|error| error.to_string())?
    };
    Ok(Listening {
        port,
        stop,
        open,
        waits: Some(waits),
    })
}

fn wait(
    listener: &TcpListener,
    stop: &AtomicBool,
    open: &Arc<Mutex<Open>>,
    serve: &Arc<dyn Serve>,
) {
    let next = AtomicU64::new(0);
    loop {
        let taken = listener.accept();
        if stop.load(Ordering::SeqCst) {
            return;
        }
        let Ok((stream, from)) = taken else {
            // Out of files, say: not again at once.
            std::thread::sleep(Duration::from_millis(100));
            continue;
        };
        let ip = from.ip().to_canonical();
        if !is_near(ip) {
            continue;
        }
        let id = next.fetch_add(1, Ordering::Relaxed);
        {
            let mut open = lock(open);
            if !open.room(ip) {
                continue;
            }
            let Ok(held) = stream.try_clone() else {
                continue;
            };
            open.connections.insert(
                id,
                Held {
                    stream: held,
                    ip,
                    known: false,
                    sent_on: false,
                },
            );
        }
        let done = Done {
            open: open.clone(),
            id,
        };
        let serve = serve.clone();
        // When no thread is to be had, `done` goes with the closure and the
        // connection closes.
        let _ = std::thread::Builder::new()
            .name("hub phone".into())
            .stack_size(STACK)
            .spawn(move || {
                talk(stream, serve.as_ref(), &done);
            });
    }
}

/// Takes a connection off the list when its thread ends, however it does.
struct Done {
    open: Arc<Mutex<Open>>,
    id: u64,
}

impl Drop for Done {
    fn drop(&mut self) {
        lock(&self.open).connections.remove(&self.id);
    }
}

/// One connection: its request and the answer.
fn talk(mut stream: TcpStream, serve: &dyn Serve, own: &Done) {
    let _ = stream.set_nodelay(true);
    let refuse = |stream: &mut TcpStream, refusal: Refusal| {
        let (status, said) = match refusal {
            Refusal::Gone => return,
            Refusal::Bad => (400, "bad request"),
            Refusal::HeadTooLarge => (431, "the request's head is too large"),
            Refusal::BodyTooLarge => (413, "that is too large"),
            Refusal::LengthRequired => (411, "say how long the body is"),
        };
        let _ = Answer::error(status, said).send(stream, false);
        // What is still coming is taken for a moment, or the connection
        // would be cut with the answer unread.
        let _ = stream.shutdown(Shutdown::Write);
        let until = Instant::now() + DRAIN;
        let (mut part, mut left) = ([0; 4096], 256 * 1024_usize);
        while left > 0 {
            let pause = Instant::now() + Duration::from_millis(200);
            match http::read_by(stream, &mut part, until.min(pause)) {
                Ok(count) => left = left.saturating_sub(count),
                Err(_) => return,
            }
        }
    };
    let mut request = match http::read(&mut stream) {
        Ok(request) => request,
        Err(refusal) => return refuse(&mut stream, refusal),
    };
    // Before it is let in: what is cut after that finds it.
    let (known, sent_on) = (serve.knows(&request), serve.is_sent_on(&request));
    if let Some(held) = lock(&own.open).connections.get_mut(&own.id) {
        (held.known, held.sent_on) = (known, sent_on);
    }
    let limit = serve.body_limit(&request);
    let body = match request.body(&mut stream, limit) {
        Ok(body) => body,
        Err(refusal) => return refuse(&mut stream, refusal),
    };
    match serve.answer(&request, &body) {
        Reply::Answer(answer) => {
            let _ = answer.send(&mut stream, request.method == "HEAD");
        }
        Reply::Stream(go_on) => go_on(stream),
    }
}

impl Listening {
    /// The connections open now.
    pub fn connections(&self) -> usize {
        lock(&self.open).connections.len()
    }

    /// Ends every connection there is, and goes on listening: for a link
    /// that is no longer good. `but` is the one that asked for it.
    pub fn cut_all(&self, but: Option<SocketAddr>) {
        for held in lock(&self.open).connections.values() {
            if but.is_some() && held.stream.peer_addr().ok() == but {
                continue;
            }
            let _ = held.stream.shutdown(Shutdown::Both);
        }
    }

    /// Ends what was sent on from elsewhere, and leaves the phones here.
    pub fn cut_sent_on(&self) {
        for held in lock(&self.open).connections.values() {
            if held.sent_on {
                let _ = held.stream.shutdown(Shutdown::Both);
            }
        }
    }
}

impl Drop for Listening {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // It waits for a connection: here is one.
        let there = SocketAddr::from((Ipv4Addr::LOCALHOST, self.port));
        let woken = TcpStream::connect_timeout(&there, Duration::from_secs(1)).is_ok();
        if let Some(waits) = self.waits.take()
            && woken
        {
            let _ = waits.join();
        }
        self.cut_all(None);
    }
}

/// How many wrong links an address may try, and in how long.
const WRONG: usize = 20;
const WRONG_MS: i64 = 60_000;
const WATCHED: usize = 256;

/// Addresses that keep trying links that are none.
#[derive(Default)]
pub struct Wrong(HashMap<IpAddr, (usize, i64)>);

impl Wrong {
    /// The seconds an address has to wait, when it has tried too many.
    pub fn waits(&self, ip: IpAddr, now: i64) -> Option<i64> {
        let (count, since) = self.0.get(&ip)?;
        let left = since + WRONG_MS - now;
        (*count >= WRONG && left > 0).then_some((left + 999) / 1000)
    }

    pub fn count(&mut self, ip: IpAddr, now: i64) {
        if self.0.len() >= WATCHED && !self.0.contains_key(&ip) {
            self.0.retain(|_, (_, since)| now - *since < WRONG_MS);
            // Still full: many addresses at once. The oldest gives way.
            if self.0.len() >= WATCHED
                && let Some(oldest) = (self.0.iter())
                    .min_by_key(|(_, (_, since))| *since)
                    .map(|(ip, _)| *ip)
            {
                self.0.remove(&oldest);
            }
        }
        let one = self.0.entry(ip).or_insert((0, now));
        if now - one.1 >= WRONG_MS {
            *one = (0, now);
        }
        one.0 += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    struct Echo;

    impl Serve for Echo {
        fn body_limit(&self, _: &Request) -> usize {
            16
        }

        fn knows(&self, request: &Request) -> bool {
            request.path == "/known"
        }

        fn answer(&self, request: &Request, body: &[u8]) -> Reply {
            let said = format!("{} {} {}", request.method, request.path, body.len());
            Answer::text(200, &said).into()
        }
    }

    fn say(port: u16, text: &str) -> String {
        let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        stream.write_all(text.as_bytes()).unwrap();
        let mut answer = String::new();
        let _ = stream.read_to_string(&mut answer);
        answer
    }

    #[test]
    fn it_answers_one_request_and_refuses_what_is_too_large() {
        let up = start(Ports::Any, Reach::Here, None, Arc::new(Echo)).unwrap();
        let answer = say(
            up.port,
            "POST /a?b HTTP/1.1\r\nContent-Length: 3\r\n\r\nxyz",
        );
        assert!(answer.starts_with("HTTP/1.1 200 OK\r\n"), "{answer}");
        assert!(answer.contains("Connection: close") && answer.ends_with("\r\n\r\nPOST /a 3"));
        assert!(!answer.contains("Access-Control"));
        let answer = say(up.port, "HEAD /a HTTP/1.1\r\n\r\n");
        assert!(answer.contains("Content-Length: 9\r\n") && answer.ends_with("\r\n\r\n"));
        let answer = say(up.port, "POST / HTTP/1.1\r\nContent-Length: 17\r\n\r\n");
        assert!(answer.starts_with("HTTP/1.1 413 "), "{answer}");
        let long = format!("GET / HTTP/1.1\r\nX: {}\r\n\r\n", "a".repeat(20_000));
        let answer = say(up.port, &long);
        assert!(answer.starts_with("HTTP/1.1 431 "), "{answer}");
        assert!(say(up.port, "hello\r\n\r\n").starts_with("HTTP/1.1 400 "));
    }

    #[test]
    fn one_address_has_so_many_connections_and_stopping_ends_them() {
        let up = start(Ports::Any, Reach::Here, None, Arc::new(Echo)).unwrap();
        let mut held: Vec<TcpStream> = (0..FROM_ONE + 3)
            .map(|_| TcpStream::connect((Ipv4Addr::LOCALHOST, up.port)).unwrap())
            .collect();
        // The last ones are closed at once, unanswered.
        let last = held.last_mut().unwrap();
        last.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        assert!(matches!(last.read(&mut [0; 1]), Ok(0) | Err(_)));
        assert!(up.connections() <= FROM_ONE);
        let port = up.port;
        drop(up);
        let first = &mut held[0];
        first
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        assert!(matches!(first.read(&mut [0; 1]), Ok(0) | Err(_)));
        assert!(!answers(port), "the port is free again");
    }

    #[test]
    fn a_test_never_opens_a_door() {
        for (ports, reach) in [
            (Ports::Usual, Reach::Here),
            (Ports::Any, Reach::Network),
            (Ports::Exactly(FIRST), Reach::Here),
            (Ports::Exactly(LAST), Reach::Here),
        ] {
            assert!(bind(ports, reach, None).is_err());
        }
    }

    #[test]
    fn wrong_links_are_counted_by_address() {
        let ip = |last| IpAddr::from([192, 0, 2, last]);
        let mut wrong = Wrong::default();
        for _ in 0..WRONG {
            assert_eq!(wrong.waits(ip(1), 1000), None);
            wrong.count(ip(1), 1000);
        }
        assert_eq!(wrong.waits(ip(1), 1000), Some(60));
        assert_eq!(wrong.waits(ip(2), 1000), None);
        assert_eq!(wrong.waits(ip(1), 1000 + WRONG_MS), None);
        for at in 0..1000u32 {
            wrong.count(IpAddr::from(at.to_be_bytes()), 2000);
        }
        assert!(wrong.0.len() <= WATCHED);
    }

    #[test]
    fn an_agents_copy_is_refused_a_door_to_the_network() {
        test_mode::during(|| {
            let said = bind(Ports::Any, Reach::Network, None).unwrap_err();
            assert!(said.contains("agent test mode"), "{said}");
            assert!(bind(Ports::Any, Reach::Here, None).is_ok());
        });
    }

    /// Connections that say nothing give way to those that come after, and
    /// never one that showed what lets it in.
    #[test]
    fn silent_connections_keep_nobody_out() {
        let up = start(Ports::Any, Reach::Here, None, Arc::new(Echo)).unwrap();
        let connect = || TcpStream::connect((Ipv4Addr::LOCALHOST, up.port)).unwrap();
        // One that is known, and still sending its body.
        let mut known = connect();
        write!(
            known,
            "POST /known HTTP/1.1\r\nHost: h\r\nContent-Length: 4\r\n\r\nab"
        )
        .unwrap();
        for _ in 0..200 {
            if lock(&up.open).connections.values().any(|held| held.known) {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let silent: Vec<_> = (0..FROM_ONE + 8).map(|_| connect()).collect();
        let mut late = connect();
        write!(late, "GET /late HTTP/1.1\r\nHost: h\r\n\r\n").unwrap();
        let read = |stream: &mut TcpStream| {
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut answer = String::new();
            stream.read_to_string(&mut answer).unwrap();
            answer
        };
        assert!(read(&mut late).ends_with("GET /late 0"));
        assert!(up.connections() <= FROM_ONE);
        write!(known, "cd").unwrap();
        assert!(read(&mut known).ends_with("POST /known 4"));
        drop(silent);
    }

    #[test]
    fn a_refused_request_that_trickles_on_is_let_go() {
        let up = start(Ports::Any, Reach::Here, None, Arc::new(Echo)).unwrap();
        let mut slow = TcpStream::connect((Ipv4Addr::LOCALHOST, up.port)).unwrap();
        write!(
            slow,
            "POST /x HTTP/1.1\r\nHost: h\r\nContent-Length: 999999\r\n\r\n"
        )
        .unwrap();
        let mut answer = [0; 12];
        std::io::Read::read_exact(&mut slow, &mut answer).unwrap();
        assert_eq!(&answer, b"HTTP/1.1 413");
        let since = Instant::now();
        while up.connections() > 0 {
            assert!(since.elapsed() < Duration::from_secs(8), "it is still held");
            let _ = slow.write_all(b"x");
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}
