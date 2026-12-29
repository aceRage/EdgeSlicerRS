//! Where the system's browser hands a Bambu Lab sign-in back: a listener
//! on this machine alone, for as long as one sign-in may take.
//!
//! The reference: `HttpServer.cpp` `bbl_auth_handle_request` (the answer
//! and the page it shows), `LoginTicketGate.hpp` (a ticket is taken once,
//! however often the browser brings it), `GUI_App::start_http_server`
//! (the port).
//!
//! **Differs**: the reference's listener stays until the app is closed and
//! takes a sign-in at any time. This one is there for [`TIME`] and takes
//! none before the sign-in page sent somebody to the browser
//! ([`Callback::arm`]), so that no other page can sign the app in to an
//! account of its choosing. Tokens in the address (`access_token=`, an
//! older form of Bambu's) are not read: a ticket is what comes.

use std::{
    io::{Read, Write},
    net::{Ipv4Addr, TcpListener, TcpStream},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

use super::account::credential_ok;

/// `BBL_LOGIN_CALLBACK_PORT` (HttpServer.hpp): not Bambu Studio's 13618, so
/// that both can run. Another one where it is taken.
pub const PORT: u16 = 13650;

/// How long somebody may take in the browser.
pub const TIME: Duration = Duration::from_secs(15 * 60);

/// How long a browser that asks once more is still answered afterwards.
const AFTERWARDS: Duration = Duration::from_secs(20);

/// The most of a request that is read: a ticket is at most 8 KiB.
const LONGEST: usize = 32 * 1024;

/// The listener. Dropped, it is closed.
pub struct Callback {
    port: u16,
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

struct Shared {
    port: u16,
    armed: AtomicBool,
    until: Mutex<Instant>,
    /// The ticket taken last and whether it signed in: held while it is
    /// looked at, so that a second request with it waits for the answer.
    taken: Mutex<Option<(String, bool)>>,
    exchange: Box<dyn Fn(&str) -> bool + Send + Sync>,
}

impl Callback {
    /// Listens, on `port` or where that is taken on any. `exchange` signs
    /// in with a ticket and answers whether it did; it is asked once for
    /// each ticket.
    pub fn start(
        port: u16,
        exchange: impl Fn(&str) -> bool + Send + Sync + 'static,
    ) -> std::io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))
            .or_else(|_| TcpListener::bind((Ipv4Addr::LOCALHOST, 0)))?;
        listener.set_nonblocking(true)?;
        let port = listener.local_addr()?.port();
        let shared = Arc::new(Shared {
            port,
            armed: AtomicBool::new(false),
            until: Mutex::new(Instant::now() + TIME),
            taken: Mutex::new(None),
            exchange: Box::new(exchange),
        });
        let serving = shared.clone();
        let thread = std::thread::spawn(move || {
            while serving.open() {
                match listener.accept() {
                    // On a thread of its own: a browser opens connections
                    // ahead on which it asks nothing.
                    Ok((stream, _)) => {
                        let shared = serving.clone();
                        std::thread::spawn(move || {
                            let _ = shared.answer(stream);
                        });
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(50)),
                }
            }
        });
        Ok(Self {
            port,
            shared,
            thread: Some(thread),
        })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// Whether it still listens.
    pub fn open(&self) -> bool {
        self.shared.open()
    }

    /// Somebody was sent to the browser: what comes from it is taken.
    pub fn arm(&self) {
        self.shared.close_at(Instant::now() + TIME);
        self.shared.armed.store(true, Ordering::SeqCst);
    }

    /// Whether a sign-in from the browser is waited for.
    pub fn waiting(&self) -> bool {
        self.shared.armed.load(Ordering::SeqCst) && self.shared.open()
    }

    /// Signed in: nothing new is taken, and it closes shortly.
    pub fn done(&self) {
        self.shared.armed.store(false, Ordering::SeqCst);
        self.shared.close_at(Instant::now() + AFTERWARDS);
    }
}

impl Drop for Callback {
    fn drop(&mut self) {
        self.shared.close_at(Instant::now());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Shared {
    fn open(&self) -> bool {
        Instant::now() < *self.until.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn close_at(&self, at: Instant) {
        *self.until.lock().unwrap_or_else(PoisonError::into_inner) = at;
    }

    fn answer(&self, mut stream: TcpStream) -> std::io::Result<()> {
        // Taken over from the listener on some systems.
        stream.set_nonblocking(false)?;
        stream.set_read_timeout(Some(Duration::from_secs(10)))?;
        stream.set_write_timeout(Some(Duration::from_secs(10)))?;
        let mut asked = Vec::new();
        let mut part = [0; 4096];
        while !asked.windows(4).any(|end| end == b"\r\n\r\n") {
            let read = stream.read(&mut part)?;
            if read == 0 || asked.len() + read > LONGEST {
                return Ok(());
            }
            asked.extend_from_slice(&part[..read]);
        }
        let signed_in = ticket(&String::from_utf8_lossy(&asked), self.port)
            .and_then(|ticket| self.take(ticket));
        let (status, page) = match signed_in {
            Some(signed_in) => ("200 OK", result_page(signed_in)),
            None => ("404 Not Found", "404 Not Found\n".to_owned()),
        };
        let kind = if signed_in.is_some() { "html" } else { "plain" };
        // The address held the ticket: not kept, and not told to anybody.
        write!(
            stream,
            "HTTP/1.1 {status}\r\nContent-Type: text/{kind}; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nContent-Security-Policy: default-src 'none'; style-src 'unsafe-inline'\r\nConnection: close\r\n\r\n{page}",
            page.len()
        )?;
        stream.flush()
    }

    /// Whether `ticket` signed in: looked at once, and None where no
    /// sign-in from the browser is waited for.
    fn take(&self, ticket: String) -> Option<bool> {
        let mut taken = self.taken.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, signed_in)) = taken.as_ref().filter(|(before, _)| *before == ticket) {
            return Some(*signed_in);
        }
        if !self.armed.load(Ordering::SeqCst) {
            return None;
        }
        let signed_in = (self.exchange)(&ticket);
        *taken = Some((ticket, signed_in));
        Some(signed_in)
    }
}

/// The ticket a request brings (`LoginTicketGate::extract_ticket`): a GET
/// to this listener with a whole `ticket=` in its query. The browser's
/// other questions (`/favicon.ico`) have none.
fn ticket(request: &str, port: u16) -> Option<String> {
    let mut lines = request.split("\r\n");
    let mut first = lines.next()?.split(' ');
    let (method, target) = (first.next()?, first.next()?);
    let host = lines
        .take_while(|line| !line.is_empty())
        .filter_map(|line| line.split_once(':'))
        .find(|(name, _)| name.eq_ignore_ascii_case("host"))
        .map(|(_, host)| host.trim().to_ascii_lowercase())?;
    let here = host == format!("localhost:{port}") || host == format!("127.0.0.1:{port}");
    if method != "GET" || !here {
        return None;
    }
    // `form_urlencoded` reads a bare "+" as a space; a ticket may hold one.
    let query = target.split_once('?')?.1.replace('+', "%2B");
    url::form_urlencoded::parse(query.as_bytes())
        .find(|(key, _)| key == "ticket")
        .map(|(_, ticket)| ticket.into_owned())
        .filter(|ticket| credential_ok(ticket))
}

/// The page the browser is left on (`ResponseLoginResult::page_html`): the
/// app's own, not Bambu's, which would go on to Bambu Studio. In English,
/// as the reference's is.
fn result_page(signed_in: bool) -> String {
    let (title, text) = if signed_in {
        (
            "Signed in to Bambu Lab",
            "EdgeSlicerRS is signed in to your Bambu Lab account. You can close this tab and return to EdgeSlicerRS.",
        )
    } else {
        (
            "Bambu Lab sign-in did not complete",
            "EdgeSlicerRS could not finish signing in to your Bambu Lab account. Close this tab and sign in again from EdgeSlicerRS.",
        )
    };
    format!(
        "<!DOCTYPE html>\n<html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"><title>{title} - EdgeSlicerRS</title><style>:root{{color-scheme:dark light}}body{{margin:0;min-height:100vh;display:grid;place-items:center;font:16px/1.5 system-ui,sans-serif}}main{{max-width:26rem;padding:2rem;text-align:center}}h1{{font-size:1.25rem}}</style></head><body><main><h1>{title}</h1><p>{text}</p></main></body></html>\n"
    )
}

#[cfg(test)]
#[path = "callback_tests.rs"]
mod tests;
