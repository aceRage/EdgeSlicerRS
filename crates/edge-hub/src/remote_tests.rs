//! Remote access against a stand-in for Tailscale's program: a script that
//! keeps what it "serves" in a file and writes down what it was told.

use super::*;

/// What `status --json` says of a computer that is ready.
const HUB: &str = "0123456789abcdef";
const READY: &str = r#"{"BackendState":"Running","Self":{"DNSName":"Shed.tail0000.ts.net.","UserID":7},"User":{"7":{"LoginName":"Me@example.com"}},"CertDomains":["shed.tail0000.ts.net"]}"#;

/// A hub's door at a port, and how often what is open was ended.
#[derive(Default)]
struct At {
    port: Mutex<Option<u16>>,
    cuts: std::sync::atomic::AtomicUsize,
}

impl At {
    fn new(port: Option<u16>) -> Self {
        Self {
            port: Mutex::new(port),
            ..Self::default()
        }
    }
}

impl Door for At {
    fn port(&self) -> Option<u16> {
        *lock(&self.port)
    }

    fn cut(&self) {
        self.cuts.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }
}

/// A wish, done; whether it needs no other try.
fn wish(remote: &Remote, on: Option<bool>, port: Option<u16>) -> (Standing, bool) {
    let is_so = (remote.wish(on)).is_none_or(|wish| remote.settle(wish, &At::new(port)));
    (remote.standing(), is_so)
}

fn turn(remote: &Remote, on: bool, port: Option<u16>) -> Standing {
    wish(remote, Some(on), port).0
}

#[test]
fn what_tailscale_serves_is_read_and_nothing_else_is_taken_for_ours() {
    let said = |text: &str| served(&serde_json::from_str(text).unwrap());
    assert_eq!(said("{}"), Served::default());
    let ours = r#"{"TCP":{"443":{"HTTPS":true}},"Web":{"a.ts.net:443":{"Handlers":{"/":{"Proxy":"http://127.0.0.1:4100"}}}}}"#;
    let ours = said(ours);
    assert_eq!(
        (ours.port, ours.is_other, ours.is_funnel),
        (Some(4100), false, false)
    );
    for other in [
        r#"{"Web":{"a.ts.net:443":{"Handlers":{"/":{"Path":"/srv"}}}}}"#,
        r#"{"Web":{"a.ts.net:443":{"Handlers":{"/":{"Proxy":"http://127.0.0.1:4100"},"/b":{"Proxy":"http://127.0.0.1:1"}}}}}"#,
        r#"{"Web":{"a.ts.net:443":{"Handlers":{"/":{"Proxy":"http://10.0.0.9:4100"}}}}}"#,
        r#"{"TCP":{"443":{"TCPForward":"127.0.0.1:22"}}}"#,
        r#"{"Foreground":{"x":{"Web":{"a.ts.net:443":{"Handlers":{"/":{"Text":"hi"}}}}}}}"#,
    ] {
        assert!(said(other).is_other, "{other}");
    }
    assert!(said(r#"{"AllowFunnel":{"a.ts.net:443":true}}"#).is_funnel);
    // Another port is the person's own business.
    let elsewhere = r#"{"AllowFunnel":{"a.ts.net:8443":true},"Web":{"a.ts.net:8443":{"Handlers":{"/":{"Text":"hi"}}}}}"#;
    assert_eq!(said(elsewhere), Served::default());
}

#[test]
fn a_page_to_be_opened_is_found_in_what_it_prints() {
    let said = "Serve is not enabled on your tailnet.\nTo enable, visit:\n\n   https://login.tailscale.com/f/serve?node=abc\n";
    assert_eq!(
        asks(said).unwrap(),
        "https://login.tailscale.com/f/serve?node=abc"
    );
    assert_eq!(
        asks("HTTPS certificates are not enabled").unwrap(),
        DNS_PAGE
    );
    assert_eq!(
        asks("Available within your tailnet:\nhttps://a.ts.net/"),
        None
    );
}

#[test]
fn a_test_never_looks_for_the_persons_own_tailscale() {
    let folder = tempfile::tempdir().unwrap();
    let remote = Remote::open(folder.path(), None, HUB);
    assert_eq!(remote.standing(), Standing::default());
    let standing = turn(&remote, true, Some(4100));
    assert_eq!(standing.state, State::NotInstalled);
    assert!(
        standing
            .action
            .unwrap()
            .1
            .starts_with("https://tailscale.com/download/")
    );
    assert!(!remote.is_on() && remote.link("t").is_empty());
    assert!(!folder.path().join("remote.json").exists());
}

#[cfg(unix)]
pub(crate) mod stand_in {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    /// The stand-in, in a folder of its own.
    pub(crate) struct Tailscale(pub tempfile::TempDir);

    const SCRIPT: &str = r#"#!/bin/sh
cd "$(dirname "$0")" || exit 9
echo "$*" >> told
echo "Warning: a version of its own" >&2
case "$*" in
  "status --json") cat status ;;
  "serve status --json") if [ -f deaf ]; then exit 1; fi; cat serves ;;
  "serve --bg --https=443 http://127.0.0.1:"*)
    if [ -f asks ]; then cat asks; exec sleep 30; fi
    if [ -f slow ]; then touch waits; while [ -f slow ]; do sleep 0.05; done; fi
    port=${4##*:}
    printf '{"Web":{"shed.tail0000.ts.net:443":{"Handlers":{"/":{"Proxy":"http://127.0.0.1:%s"}}}}}' "$port" > serves ;;
  "serve --https=443 off") if [ -f stuck ]; then exit 1; fi; echo "{}" > serves ;;
  *) echo "not a command of this hub" >&2; exit 2 ;;
esac
"#;

    impl Tailscale {
        pub(crate) fn new() -> Self {
            let it = Self(tempfile::tempdir().unwrap());
            it.put("status", READY);
            it.put("serves", "{}");
            it.put("tailscale", SCRIPT);
            let mode = std::fs::Permissions::from_mode(0o700);
            std::fs::set_permissions(it.program(), mode).unwrap();
            it
        }

        pub(crate) fn program(&self) -> PathBuf {
            self.0.path().join("tailscale")
        }

        pub(crate) fn put(&self, name: &str, text: &str) {
            std::fs::write(self.0.path().join(name), text).unwrap();
        }

        fn drop(&self, name: &str) {
            std::fs::remove_file(self.0.path().join(name)).unwrap();
        }

        /// Until it is so.
        fn until(&self, is_so: impl Fn(&Self) -> bool) {
            let until = Instant::now() + Duration::from_secs(20);
            while !is_so(self) {
                assert!(Instant::now() < until, "{}", self.get("told"));
                std::thread::sleep(Duration::from_millis(20));
            }
        }

        fn is_empty(&self) -> bool {
            self.get("serves").trim() == "{}"
        }

        pub(crate) fn get(&self, name: &str) -> String {
            std::fs::read_to_string(self.0.path().join(name)).unwrap_or_default()
        }
    }

    fn remote(tailscale: &Tailscale) -> (tempfile::TempDir, Remote) {
        let folder = tempfile::tempdir().unwrap();
        let remote = Remote::open(folder.path(), Some(tailscale.program()), HUB);
        (folder, remote)
    }

    #[test]
    fn it_is_published_and_taken_away_again_and_stays_on() {
        let tailscale = Tailscale::new();
        let (folder, remote) = remote(&tailscale);
        assert_eq!(turn(&remote, true, None).state, State::Off);
        assert!(!remote.is_on());
        let standing = turn(&remote, true, Some(4100));
        assert_eq!(standing.state, State::Serving, "{standing:?}");
        assert_eq!(remote.link("tok"), "https://shed.tail0000.ts.net/r/tok/");
        assert!(tailscale.get("serves").contains("127.0.0.1:4100"));

        // It ended without a word, and comes back at another port.
        let again = Remote::open(folder.path(), Some(tailscale.program()), HUB);
        assert_eq!(
            (again.is_on(), again.standing().state),
            (true, State::Looking)
        );
        let settle = |port| wish(&again, None, port);
        settle(Some(4200));
        assert_eq!(again.standing().state, State::Serving);
        assert!(tailscale.get("serves").contains("127.0.0.1:4200"));
        // It closes and stays turned on.
        settle(None);
        assert_eq!(tailscale.get("serves").trim(), "{}");
        assert!(again.is_on() && again.standing().state == State::Off);
        settle(Some(4200));
        assert_eq!(turn(&again, false, Some(4200)).state, State::Off);
        assert_eq!(tailscale.get("serves").trim(), "{}");
        assert!(!again.is_on() && again.link("tok").is_empty());
        assert!(!tailscale.get("told").contains("funnel"));

        // Signed in with another account: not published for that one.
        assert_eq!(turn(&again, true, Some(4200)).state, State::Serving);
        tailscale.put("status", &READY.replace("Me@", "You@"));
        settle(Some(4200));
        assert_eq!(again.standing().state, State::Error);
        assert_eq!(tailscale.get("serves").trim(), "{}");
        assert_eq!(turn(&again, false, None).state, State::Off);

        // Off, nothing is run.
        let told = tailscale.get("told");
        settle(Some(4200));
        assert_eq!(tailscale.get("told"), told);
        let mode = std::fs::metadata(folder.path().join("remote.json"))
            .unwrap()
            .permissions();
        assert_eq!(mode.mode() & 0o777, 0o600);
    }

    #[test]
    fn what_is_missing_is_said_and_it_stays_off() {
        let tailscale = Tailscale::new();
        let (_folder, remote) = remote(&tailscale);
        for (status, state) in [
            (r#"{"BackendState":"NeedsLogin"}"#, State::NotSignedIn),
            (r#"{"BackendState":"Stopped"}"#, State::NotRunning),
            ("the daemon is not there", State::Error),
            ("", State::Error),
            (
                &READY.replace(r#"["shed.tail0000.ts.net"]"#, "null"),
                State::HttpsOff,
            ),
            (
                &READY.replace("Me@example.com", "tagged-devices"),
                State::Error,
            ),
        ] {
            tailscale.put("status", status);
            let standing = turn(&remote, true, Some(4100));
            assert_eq!(standing.state, state, "{status}");
            assert!(!standing.message.is_empty() && !remote.is_on());
        }
        tailscale.put("status", READY);
        // It waits for a page to be opened: nobody waits with it.
        tailscale.put(
            "asks",
            "To enable, visit:\n https://login.tailscale.com/f/serve?node=x\n",
        );
        let begun = Instant::now();
        let standing = turn(&remote, true, Some(4100));
        assert!(begun.elapsed() < Duration::from_secs(20));
        assert_eq!(standing.state, State::HttpsOff);
        let (_, page) = standing.action.unwrap();
        assert_eq!(page, "https://login.tailscale.com/f/serve?node=x");
        assert!(!remote.is_on());
    }

    #[test]
    fn what_else_is_served_stays_and_a_funnel_is_never_joined() {
        let tailscale = Tailscale::new();
        let (_folder, remote) = remote(&tailscale);
        let other = r#"{"Web":{"shed.tail0000.ts.net:443":{"Handlers":{"/":{"Proxy":"http://127.0.0.1:9"}}}}}"#;
        let funnel = r#"{"AllowFunnel":{"shed.tail0000.ts.net:443":true}}"#;
        for (serves, state) in [(other, State::Taken), (funnel, State::Open)] {
            tailscale.put("serves", serves);
            assert_eq!(turn(&remote, true, Some(4100)).state, state);
            assert_eq!(turn(&remote, false, Some(4100)).state, State::Off);
            assert_eq!(tailscale.get("serves"), serves);
        }
        assert!(!tailscale.get("told").contains("--bg"));
        assert!(!tailscale.get("told").contains("off"));
    }

    #[test]
    fn a_program_that_never_answers_is_not_waited_for() {
        let folder = tempfile::tempdir().unwrap();
        let program = folder.path().join("slow");
        std::fs::write(&program, "#!/bin/sh\nexec sleep 30\n").unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700)).unwrap();
        let begun = Instant::now();
        let ran = run(&program, &["status"], Duration::from_millis(200), &|| true);
        assert!(matches!(ran, Ran::TimedOut) && begun.elapsed() < Duration::from_secs(5));
    }

    fn settled(hub: &crate::Hub) -> Value {
        let until = Instant::now() + Duration::from_secs(20);
        loop {
            let remote = hub.state()["remote"].clone();
            if remote["state"] != "looking" {
                return remote;
            }
            assert!(Instant::now() < until, "{remote}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Through the hub's own door: what Tailscale sends on is let in for the
    /// person's own devices alone, and with the link like anybody else.
    #[test]
    fn what_comes_through_tailscale_is_held_to_the_account_and_the_link() {
        use crate::hub::tests::{SECRET, Up};
        let tailscale = Tailscale::new();
        let up = Up::of(|config| {
            config.tailscale = Some(tailscale.program());
            config.control = Some(SECRET.into());
        });
        let mine = "Tailscale-User-Login: me@example.com\r\nX-Forwarded-For: 100.64.0.9\r\nX-Forwarded-Proto: https\r\n";
        let ask = |rest: &str, headers: &str| {
            let (status, _, body) = up.ask("GET", &format!("/r/{}{rest}", up.token), headers, "");
            (status, body)
        };
        // Off, whatever still sends to it is turned away.
        assert_eq!(ask("/pair", mine).0, 403);
        assert_eq!(ask("/pair", "").0, 200);
        assert_eq!(up.get("/pair").1["urls"]["remote"], "");
        assert_eq!(tailscale.get("told"), "", "nothing is run while it is off");

        up.hub.remote(Some(true)).unwrap();
        let remote = settled(&up.hub);
        assert_eq!(
            (&remote["on"], &remote["state"]),
            (&json!(true), &json!("serving")),
            "{remote}"
        );
        let link = format!("https://shed.tail0000.ts.net/r/{}/", up.token);
        assert_eq!(remote["link"], json!(link));
        for (path, at) in [
            ("/pair", "/urls/remote"),
            ("/summary", "/remote_url"),
            ("/state", "/remote_url"),
        ] {
            assert_eq!(up.get(path).1.pointer(at), Some(&json!(link)), "{path}");
        }

        assert_eq!(ask("/pair", mine).0, 200);
        for refused in [
            // Another's device, somebody nobody names, the internet.
            &mine.replace("me@", "you@"),
            "X-Forwarded-For: 100.64.0.9\r\n",
            "Via: 1.1 other\r\n",
            &format!("{mine}Tailscale-Funnel-Request: ?1\r\n"),
            // No address, or this computer's own.
            "Tailscale-User-Login: me@example.com\r\n",
            &mine.replace("100.64.0.9", "127.0.0.1"),
            &mine.replace("100.64.0.9", "::ffff:127.0.0.1"),
        ] {
            let (status, body) = ask("/pair", refused);
            assert_eq!(status, 403, "{refused}");
            assert!(!body.contains("example.com") && !body.contains(&up.token));
            assert_eq!(ask("/", refused).0, 403);
        }
        // It opens neither the commands of this computer nor pairing.
        let secret = format!("{mine}X-Hub-Secret: {SECRET}\r\n");
        assert_eq!(up.ask("POST", "/hub/state", &secret, "{}").0, 403);
        let json = format!("{mine}Content-Type: application/json\r\n");
        assert_eq!(up.ask("POST", "/discover/v1/pair", &json, "{}").0, 403);
        // Nor does it say who this is, not even with a name of its own.
        for host in ["shed.tail0000.ts.net", "localhost"] {
            let mut stream = TcpStream::connect(("127.0.0.1", up.port)).unwrap();
            let head = format!("GET /discover/v1/id HTTP/1.1\r\nHost: {host}\r\n{mine}\r\n");
            stream.write_all(head.as_bytes()).unwrap();
            let mut said = String::new();
            stream.read_to_string(&mut said).unwrap();
            assert!(said.starts_with("HTTP/1.1 403 ") && !said.contains("hubid"));
        }

        // Wrong links are counted for the phone they come from.
        let wrong = |from: &str| {
            let headers = mine.replace("100.64.0.9", from);
            up.ask("GET", "/r/abcdefghijkmnp/", &headers, "").0
        };
        let refused = (0..200).any(|_| wrong("100.64.0.9") == 429);
        assert!(refused);
        assert_eq!(wrong("100.64.0.10"), 404);
        assert_eq!(ask("/pair", mine).0, 200, "the right one still opens");

        // Closed and opened again it is published again; off, it is gone.
        up.hub.turn(false).unwrap();
        let until = Instant::now() + Duration::from_secs(20);
        while tailscale.get("serves").trim() != "{}" {
            assert!(Instant::now() < until);
            std::thread::sleep(Duration::from_millis(20));
        }
        up.hub.turn(true).unwrap();
        let port = format!("127.0.0.1:{}", up.hub.port().unwrap());
        while !tailscale.get("serves").contains(&port) {
            assert!(Instant::now() < until);
            std::thread::sleep(Duration::from_millis(20));
        }
        up.hub.remote(Some(false)).unwrap();
        assert_eq!(settled(&up.hub)["state"], "off");
        assert_eq!(tailscale.get("serves").trim(), "{}");
        assert!(!tailscale.get("told").contains("funnel"));
    }

    /// On, off, on, off, while Tailscale takes its time with the first: the
    /// last word counts, whichever thread gets there last.
    #[test]
    fn off_counts_at_once_and_a_later_wish_is_never_undone_by_an_earlier() {
        let tailscale = Tailscale::new();
        let (folder, remote) = remote(&tailscale);
        let at = At::new(Some(4100));
        tailscale.put("slow", "");
        std::thread::scope(|scope| {
            let on = remote.wish(Some(true)).unwrap();
            let first = scope.spawn({
                let (remote, at) = (&remote, &at);
                move || remote.settle(on, at)
            });
            tailscale.until(|it| it.0.path().join("waits").exists());
            let begun = Instant::now();
            let off = remote.wish(Some(false)).unwrap();
            // The later one is done first, and does not wait for Tailscale.
            assert!(remote.settle(off, &at) && first.join().unwrap());
            assert!(begun.elapsed() < Duration::from_secs(10));
            assert!(remote.settle(on, &at), "nothing is left of the first");
        });
        assert!(!remote.is_on() && remote.standing() == Standing::default());
        assert!(tailscale.is_empty() && remote.left().is_none());
        tailscale.drop("slow");

        // Between the two looks at the port phone access was turned off.
        tailscale.drop("waits");
        tailscale.put("slow", "");
        std::thread::scope(|scope| {
            let on = remote.wish(Some(true)).unwrap();
            let first = scope.spawn({
                let (remote, at) = (&remote, &at);
                move || remote.settle(on, at)
            });
            tailscale.until(|it| it.0.path().join("waits").exists());
            *lock(&at.port) = None;
            first.join().unwrap();
        });
        assert!(tailscale.is_empty() && !remote.is_on());
        tailscale.drop("slow");

        // Off that cannot be written down is off all the same, and said.
        *lock(&at.port) = Some(4100);
        turn(&remote, true, Some(4100));
        let mine = "GET /r/x/ HTTP/1.1\r\nTailscale-User-Login: me@example.com\r\nX-Forwarded-For: 100.64.0.9";
        let mine = crate::http::request(mine, "127.0.0.1");
        assert!(matches!(remote.enter(&mine), Entry::Theirs(_)));
        let file = folder.path().join("remote.json");
        std::fs::remove_file(&file).unwrap();
        std::fs::create_dir_all(file.join("in the way")).unwrap();
        let off = remote.wish(Some(false)).unwrap();
        assert!(!remote.is_on() && matches!(remote.enter(&mine), Entry::Refused(_)));
        assert!(!remote.settle(off, &at), "it is tried again");
        assert_eq!(remote.standing().state, State::Error);
        assert!(!remote.is_on() && tailscale.is_empty());
        std::fs::remove_dir_all(&file).unwrap();
        assert!(remote.settle(remote.again(off).unwrap(), &at));
        assert!(!read(&file).on && remote.again(off).is_none());
    }

    #[test]
    fn what_could_not_be_taken_away_is_said_and_tried_again() {
        let tailscale = Tailscale::new();
        let (folder, remote) = remote(&tailscale);
        for file in ["stuck", "deaf"] {
            turn(&remote, true, Some(4100));
            tailscale.put(file, "");
            let (standing, is_so) = wish(&remote, Some(false), Some(4100));
            assert_eq!((standing.state, is_so), (State::Off, false));
            assert_eq!(remote.left(), Some(NOT_TAKEN));
            assert!(left_behind(folder.path()).is_some());
            tailscale.drop(file);
            assert!(wish(&remote, None, Some(4100)).1);
            assert!(remote.left().is_none() && tailscale.is_empty());
            assert!(left_behind(folder.path()).is_none());
        }

        // At the end it goes with the hub, and what stays goes at the start.
        turn(&remote, true, Some(4100));
        tailscale.put("stuck", "");
        assert_eq!(remote.close(), Some(NOT_TAKEN));
        tailscale.drop("stuck");
        let again = Remote::open(folder.path(), Some(tailscale.program()), HUB);
        assert!(again.is_on());
        wish(&again, None, None);
        assert!(tailscale.is_empty() && again.is_on());
        wish(&again, None, Some(4100));
        assert!(!tailscale.is_empty());
        assert_eq!(again.close(), None);
        assert!(tailscale.is_empty() && read(&folder.path().join(FILE)).on);
        // And nothing more after that.
        let told = tailscale.get("told");
        turn(&again, true, Some(4100));
        assert_eq!(tailscale.get("told"), told);
    }

    /// Something listens at the port the hub had before.
    #[test]
    fn the_port_before_is_ours_only_while_no_other_program_is_there() {
        use std::net::TcpListener;
        for (says, is_ours) in [
            (
                format!(r#"{{"service":"edgeslicer-hub","hubid":"{HUB}"}}"#),
                true,
            ),
            (
                r#"{"service":"edgeslicer-hub","hubid":"another"}"#.into(),
                false,
            ),
            ("hello".into(), false),
        ] {
            let tailscale = Tailscale::new();
            let (_folder, remote) = remote(&tailscale);
            let other = TcpListener::bind("127.0.0.1:0").unwrap();
            let before = other.local_addr().unwrap().port();
            turn(&remote, true, Some(before));
            let serves = tailscale.get("serves");
            // It ends by itself: as many as ask, and one more.
            std::thread::spawn(move || {
                for stream in other.incoming().take(8) {
                    let mut stream = stream.unwrap();
                    let _ = stream.read(&mut [0; 1024]);
                    let _ = write!(stream, "HTTP/1.1 200 OK\r\n\r\n{says}");
                }
            });
            let (standing, _) = wish(&remote, None, Some(4200));
            if is_ours {
                assert_eq!(standing.state, State::Serving);
                assert!(tailscale.get("serves").contains(":4200"));
            } else {
                assert_eq!(standing.state, State::Taken);
                assert_eq!(tailscale.get("serves"), serves);
                assert!(!wish(&remote, Some(false), Some(4200)).1);
                assert_eq!(remote.left(), Some(NOT_OURS));
                assert_eq!(tailscale.get("serves"), serves);
            }
        }
    }

    /// Funnel turned on for the hub's address after it was published.
    #[test]
    fn a_funnel_turned_on_later_ends_it() {
        let tailscale = Tailscale::new();
        let (_folder, remote) = remote(&tailscale);
        turn(&remote, true, Some(4100));
        let serves = tailscale.get("serves");
        let open = r#"{"AllowFunnel":{"shed.tail0000.ts.net:443":true},"#;
        tailscale.put("serves", &serves.replacen('{', open, 1));
        assert_eq!(wish(&remote, None, Some(4100)).0.state, State::Open);
        assert!(tailscale.is_empty() && remote.is_on());
        assert_eq!(wish(&remote, None, Some(4100)).0.state, State::Serving);
    }

    /// What is open when it is turned off ends then, and what is open at
    /// home goes on.
    #[test]
    fn an_open_stream_ends_with_remote_access() {
        use crate::{
            hub::tests::Up,
            printers::tests::{Mocks, listed},
        };
        use edge_devices::hosts::mock;
        let (printer, _state) = mock::u1(mock::U1Setup {
            webcam: None,
            ..mock::U1Setup::default()
        });
        let tailscale = Tailscale::new();
        let up = Up::of(|config| {
            config.tailscale = Some(tailscale.program());
            let printer = listed("a/b", "Left", "Snapmaker U1", &printer);
            config.printers = std::sync::Arc::new(Mocks(vec![printer]));
        });
        tailscale.until(|_| up.get("/summary").1["printers"][0]["online"] == true);
        // Its camera, as the phone plays it.
        let open = |headers: &str| {
            let mut stream = TcpStream::connect(("127.0.0.1", up.port)).unwrap();
            let path = format!("/r/{}/bambu?id=a%2Fb&fps=5", up.token);
            write!(stream, "GET {path} HTTP/1.1\r\nHost: h\r\n{headers}\r\n").unwrap();
            let mut start = [0; 400];
            stream.read_exact(&mut start).unwrap();
            assert!(String::from_utf8_lossy(&start).contains("--frame"));
            stream
        };
        let is_open = |stream: &mut TcpStream| {
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let until = Instant::now() + Duration::from_millis(700);
            while Instant::now() < until {
                match stream.read(&mut [0; 4096]) {
                    Ok(1..) => {}
                    Ok(0) => return false,
                    Err(error) => {
                        return matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut);
                    }
                }
            }
            true
        };
        let mine = "Tailscale-User-Login: me@example.com\r\nX-Forwarded-For: 100.64.0.9\r\n";
        let on = || {
            up.hub.remote(Some(true)).unwrap();
            let remote = settled(&up.hub);
            assert_eq!(remote["state"], "serving", "{remote}");
        };
        on();
        let (mut away, mut home) = (open(mine), open(""));
        assert!(is_open(&mut away) && is_open(&mut home));
        up.hub.remote(Some(false)).unwrap();
        assert!(!is_open(&mut away) && is_open(&mut home));
        settled(&up.hub);

        // Another account, and a publish that fails.
        for (file, text) in [
            ("status", READY.replace("Me@", "You@")),
            ("status", r#"{"BackendState":"Stopped"}"#.into()),
        ] {
            on();
            let mut away = open(mine);
            assert!(is_open(&mut away));
            tailscale.put(file, &text);
            up.hub.remote(None).unwrap();
            assert_ne!(settled(&up.hub)["state"], "serving");
            assert!(!is_open(&mut away) && is_open(&mut home));
            tailscale.put(file, READY);
            // It comes back by itself when Tailscale does.
            tailscale.until(|_| up.hub.state()["remote"]["state"] == "serving");
        }
        let hub = up.hub;
        assert_eq!(hub.close(), None);
        assert!(tailscale.is_empty() && !is_open(&mut home));
    }

    /// A phone at home may send what Tailscale would: it says nothing there.
    #[test]
    fn from_the_network_such_headers_mean_nothing() {
        let tailscale = Tailscale::new();
        let (_folder, remote) = remote(&tailscale);
        turn(&remote, true, Some(4100));
        let head = "GET /r/x/ HTTP/1.1\r\nTailscale-User-Login: me@example.com\r\nX-Forwarded-For: 100.64.0.9";
        let request = |from| crate::http::request(head, from);
        assert_eq!(remote.enter(&request("192.168.77.9")), Entry::Own);
        let theirs = Entry::Theirs("100.64.0.9".parse().unwrap());
        assert_eq!(remote.enter(&request("127.0.0.1")), theirs);
    }
}
