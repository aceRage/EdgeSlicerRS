//! Agent test mode: how a copy of the app that an agent drives over MCP
//! (`--mcp --datadir <scratch folder>`) runs (AgentTestMode.hpp and .cpp).
//! While it is on, the copy reaches nothing but this computer: no printer,
//! no search for printers, no cloud or sign-in, no web page, no browser or
//! other program, and not the system's store of secrets.
//!
//! The cuts are at the functions that open a connection or start a program,
//! not by a tool's name, so a click on Send fails safely whatever led to it.
//! Each asks [`refuse`] or [`refuse_host`], which say no only in this mode;
//! in a normal start each is one read of a flag. An address on this computer
//! passes, for the pretend printers of a test.

use std::{
    io,
    path::{Path, PathBuf},
    sync::{
        OnceLock,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};

static ON: AtomicBool = AtomicBool::new(false);
static REFUSED: AtomicU64 = AtomicU64::new(0);

#[cfg(any(test, feature = "mock"))]
thread_local! {
    /// A test's own thread, so the tests beside it go on as they were.
    static HERE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

static SCRATCH: OnceLock<PathBuf> = OnceLock::new();

/// Where what was refused is noted, the program's own log.
static NOTE: OnceLock<fn(&str)> = OnceLock::new();

/// Turned on once, before the session is made, and never off; the copy
/// keeps everything in `scratch`, and `note` is told what is refused.
pub fn enable(scratch: &Path, note: fn(&str)) {
    let _ = NOTE.set(note);
    let _ = SCRATCH.set(scratch.to_owned());
    ON.store(true, Ordering::SeqCst);
}

/// The copy's own folder, while the mode is on.
pub fn scratch() -> Option<&'static Path> {
    SCRATCH.get().map(PathBuf::as_path)
}

pub fn enabled() -> bool {
    #[cfg(any(test, feature = "mock"))]
    if HERE.with(std::cell::Cell::get) {
        return true;
    }
    ON.load(Ordering::Relaxed)
}

/// For a test: on for this thread while `work` runs.
#[cfg(any(test, feature = "mock"))]
pub fn during<T>(work: impl FnOnce() -> T) -> T {
    HERE.with(|here| here.set(true));
    let done = work();
    HERE.with(|here| here.set(false));
    done
}

/// How many operations were refused since the start (`refused_count`).
pub fn refused() -> u64 {
    REFUSED.load(Ordering::Relaxed)
}

/// What a refused operation says of itself (`refusal`).
pub fn refusal(what: &str) -> String {
    format!("Refused in agent test mode: {what}")
}

/// Whether `what` is not to be done, because the mode is on: it is counted
/// and noted, and the caller answers with its own failure.
pub fn refuse(what: &str) -> bool {
    if !enabled() {
        return false;
    }
    REFUSED.fetch_add(1, Ordering::Relaxed);
    if let Some(note) = NOTE.get() {
        note(&refusal(what));
    }
    true
}

/// The same for a connection to `host`, which passes when that is this
/// computer. Nothing is looked up: asking for a name's address would
/// itself leave the computer, so a name but "localhost" is refused.
pub fn refuse_host(host: &str, what: &str) -> bool {
    enabled() && !loopback_host(host) && refuse(what)
}

/// [`refuse_host`] as the error of a connection.
pub fn reach(host: &str, what: &str) -> io::Result<()> {
    if refuse_host(host, what) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            refusal(what),
        ));
    }
    Ok(())
}

/// Whether `host` is this computer by its spelling alone (`loopback_host`).
pub fn loopback_host(host: &str) -> bool {
    let bare = host
        .strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'))
        .unwrap_or(host);
    bare.eq_ignore_ascii_case("localhost")
        || bare
            .parse::<std::net::IpAddr>()
            .is_ok_and(|address| address.is_loopback())
}

/// An agent of the HTTP client, which in this mode finds no address but
/// this computer's: every request, and every redirect, asks here first.
pub fn agent(config: ureq::config::Config) -> ureq::Agent {
    use ureq::unversioned::transport::DefaultConnector;
    if !enabled() {
        return config.new_agent();
    }
    ureq::Agent::with_parts(config, DefaultConnector::default(), Here::default())
}

#[derive(Debug, Default)]
struct Here(ureq::unversioned::resolver::DefaultResolver);

impl ureq::unversioned::resolver::Resolver for Here {
    fn resolve(
        &self,
        uri: &ureq::http::Uri,
        config: &ureq::config::Config,
        timeout: ureq::unversioned::transport::NextTimeout,
    ) -> Result<ureq::unversioned::resolver::ResolvedSocketAddrs, ureq::Error> {
        let host = uri.host().unwrap_or_default();
        reach(host, "a request to another host").map_err(ureq::Error::Io)?;
        self.0.resolve(uri, config, timeout)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn only_this_computers_own_addresses_pass() {
        for host in [
            "localhost",
            "LocalHost",
            "127.0.0.1",
            "127.8.0.1",
            "::1",
            "[::1]",
        ] {
            assert!(loopback_host(host), "{host}");
        }
        for host in [
            "",
            "192.168.1.20",
            "127.0.0.1.example.com",
            "localhost.example.com",
            "0.0.0.0",
            "printer.local",
            "::",
        ] {
            assert!(!loopback_host(host), "{host}");
        }
    }

    #[test]
    fn nothing_is_refused_outside_the_mode() {
        assert!(!refuse("a test"));
        assert!(!refuse_host("192.0.2.1", "a test"));
        during(|| {
            let before = refused();
            assert!(refuse("a test"));
            assert!(refuse_host("192.0.2.1", "a test"));
            assert!(!refuse_host("127.0.0.1", "a test"));
            assert!(refused() >= before + 2);
        });
        assert!(!enabled());
    }

    /// A page on this computer is read, one elsewhere is not asked for, and
    /// neither is one a page here sends the client on to.
    #[test]
    fn the_http_client_stays_on_this_computer() {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let at = format!("http://{}/", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for answer in [
                "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok",
                "HTTP/1.1 302 Found\r\nLocation: http://192.0.2.1/\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            ] {
                let (mut socket, _) = listener.accept().unwrap();
                let mut head = [0; 1024];
                let _ = std::io::Read::read(&mut socket, &mut head);
                socket.write_all(answer.as_bytes()).unwrap();
            }
        });
        during(|| {
            let agent = agent(ureq::Agent::config_builder().proxy(None).build());
            let mut read = agent.get(&at).call().unwrap();
            assert_eq!(read.body_mut().read_to_string().unwrap(), "ok");
            for address in [at.as_str(), "http://192.0.2.1/", "http://example.com/"] {
                let error = agent.get(address).call().unwrap_err().to_string();
                assert!(
                    error.contains("Refused in agent test mode"),
                    "{address}: {error}"
                );
            }
        });
    }

    /// Every place here, in the hub and in the app that opens a connection or starts a program
    /// asks this module first, in the lines above it; a new one that does
    /// not fails here (test_agent_test_mode.cpp does the same).
    #[test]
    fn every_way_out_asks_first() {
        let ways = [
            "TcpStream::connect",
            "UdpSocket::bind",
            "TcpListener::bind((address",
            "Socket::new",
            "Command::new",
            ".new_agent()",
        ];
        // What asks the system about itself, and starts nothing else:
        // the memory in use, whether Bambu Connect is installed.
        // The hub's own door, at 127.0.0.1.
        let harmless = [
            "vm_stat",
            "\"reg\"",
            "\"xdg-mime\"",
            "connect_timeout(&there",
        ];
        let mut found = 0;
        let here = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let app = here.join("../../apps/desktop/src");
        let hub = here.join("../edge-hub/src");
        let mut open = vec![here.join("src"), hub, app];
        while let Some(dir) = open.pop() {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    open.push(path);
                    continue;
                }
                let name = path.file_name().unwrap().to_string_lossy().into_owned();
                if !name.ends_with(".rs")
                    || name.contains("tests")
                    || name.contains("mock")
                    || name.ends_with("_e2e.rs")
                    || name == "test_mode.rs"
                {
                    continue;
                }
                let text = std::fs::read_to_string(&path).unwrap();
                let text = text.split("\nmod tests {").next().unwrap();
                let lines: Vec<&str> = text.lines().collect();
                for (at, line) in lines.iter().enumerate() {
                    if line.trim_start().starts_with("//")
                        || !ways.iter().any(|way| line.contains(way))
                        || harmless.iter().any(|name| {
                            line.contains(name)
                                || lines.get(at + 1).is_some_and(|next| next.contains(name))
                        })
                    {
                        continue;
                    }
                    found += 1;
                    // A long function asks once, where it begins.
                    let begins = (lines[..at].iter())
                        .rposition(|line| {
                            let line = line.trim_start();
                            line.starts_with("fn ")
                                || (line.starts_with("pub") && line.contains(" fn "))
                        })
                        .unwrap_or(0);
                    let above = &lines[begins.min(at.saturating_sub(75))..at];
                    assert!(
                        above.iter().any(|line| line.contains("test_mode::")),
                        "{}:{} reaches out without asking test_mode",
                        path.display(),
                        at + 1
                    );
                }
            }
        }
        assert!(found >= 12, "only {found} ways out were found");
    }
}
