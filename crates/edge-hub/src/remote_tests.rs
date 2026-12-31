//! Remote access against a stand-in for Tailscale's program: a script that
//! keeps what it "serves" in a file and writes down what it was told.

use super::*;

/// What `status --json` says of a computer that is ready.
const READY: &str = r#"{"BackendState":"Running","Self":{"DNSName":"Shed.tail0000.ts.net.","UserID":7},"User":{"7":{"LoginName":"Me@example.com"}},"CertDomains":["shed.tail0000.ts.net"]}"#;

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
    let remote = Remote::open(folder.path(), None);
    assert_eq!(remote.standing(), Standing::default());
    let standing = remote.turn(true, Some(4100)).unwrap();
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
  "serve status --json") cat serves ;;
  "serve --bg --https=443 http://127.0.0.1:"*)
    if [ -f asks ]; then cat asks; exec sleep 30; fi
    port=${4##*:}
    printf '{"Web":{"shed.tail0000.ts.net:443":{"Handlers":{"/":{"Proxy":"http://127.0.0.1:%s"}}}}}' "$port" > serves ;;
  "serve --https=443 off") echo "{}" > serves ;;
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

        pub(crate) fn get(&self, name: &str) -> String {
            std::fs::read_to_string(self.0.path().join(name)).unwrap_or_default()
        }
    }

    fn remote(tailscale: &Tailscale) -> (tempfile::TempDir, Remote) {
        let folder = tempfile::tempdir().unwrap();
        let remote = Remote::open(folder.path(), Some(tailscale.program()));
        (folder, remote)
    }

    #[test]
    fn it_is_published_and_taken_away_again_and_stays_on() {
        let tailscale = Tailscale::new();
        let (folder, remote) = remote(&tailscale);
        assert_eq!(
            remote.turn(true, None).unwrap_err(),
            "Turn the Mobile Hub on first."
        );
        let standing = remote.turn(true, Some(4100)).unwrap();
        assert_eq!(standing.state, State::Serving, "{standing:?}");
        assert_eq!(remote.link("tok"), "https://shed.tail0000.ts.net/r/tok/");
        assert!(tailscale.get("serves").contains("127.0.0.1:4100"));

        // The hub comes back at another port.
        let again = Remote::open(folder.path(), Some(tailscale.program()));
        assert_eq!(
            (again.is_on(), again.standing().state),
            (true, State::Looking)
        );
        again.settle(|| Some(4200));
        assert_eq!(again.standing().state, State::Serving);
        assert!(tailscale.get("serves").contains("127.0.0.1:4200"));
        // It closes and stays turned on.
        again.settle(|| None);
        assert_eq!(tailscale.get("serves").trim(), "{}");
        assert!(again.is_on() && again.standing().state == State::Off);
        again.settle(|| Some(4200));
        assert_eq!(again.turn(false, Some(4200)).unwrap().state, State::Off);
        assert_eq!(tailscale.get("serves").trim(), "{}");
        assert!(!again.is_on() && again.link("tok").is_empty());
        assert!(!tailscale.get("told").contains("funnel"));

        // Signed in with another account: not published for that one.
        assert_eq!(again.turn(true, Some(4200)).unwrap().state, State::Serving);
        tailscale.put("status", &READY.replace("Me@", "You@"));
        again.settle(|| Some(4200));
        assert_eq!(again.standing().state, State::Error);
        assert_eq!(tailscale.get("serves").trim(), "{}");
        assert_eq!(again.turn(false, None).unwrap().state, State::Off);

        // Off, nothing is run.
        let told = tailscale.get("told");
        again.settle(|| Some(4200));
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
            let standing = remote.turn(true, Some(4100)).unwrap();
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
        let standing = remote.turn(true, Some(4100)).unwrap();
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
            assert_eq!(remote.turn(true, Some(4100)).unwrap().state, state);
            assert_eq!(remote.turn(false, Some(4100)).unwrap().state, State::Off);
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
        let ran = run(&program, &["status"], Duration::from_millis(200));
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
        assert_eq!(up.ask("POST", "/hub/state", &secret, "{}").0, 404);
        let json = format!("{mine}Content-Type: application/json\r\n");
        assert_eq!(up.ask("POST", "/discover/v1/pair", &json, "{}").0, 403);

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

    /// A phone at home may send what Tailscale would: it says nothing there.
    #[test]
    fn from_the_network_such_headers_mean_nothing() {
        let tailscale = Tailscale::new();
        let (_folder, remote) = remote(&tailscale);
        remote.turn(true, Some(4100)).unwrap();
        let head = "GET /r/x/ HTTP/1.1\r\nTailscale-User-Login: me@example.com\r\nX-Forwarded-For: 100.64.0.9";
        let request = |from| crate::http::request(head, from);
        assert_eq!(remote.enter(&request("192.168.77.9")), Entry::Own);
        let theirs = Entry::Theirs("100.64.0.9".parse().unwrap());
        assert_eq!(remote.enter(&request("127.0.0.1")), theirs);
    }
}
