//! The Snapmaker account through `Session::call` and the sign-in window's
//! hand-back, against a stand-in for the account's side on 127.0.0.1. No
//! window is opened: the opener is a test's, which notes the page.

use std::{
    path::Path,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use serde_json::{Value, json};

use super::*;
use crate::hosts::{
    Connection,
    mock::{Got, Printer, Script, U1Setup, U1State, u1},
};
use crate::snapmaker::mock::Broker;

const TOKEN: &str = "T0KEN.of-the_test";

/// The account's side: `list` is what `/user/device/list` answers.
fn answering(got: &Got, list: Value) -> (u16, String) {
    let auth = got.header("Authorization").unwrap_or_default();
    let refusal = json!({ "code": 110002, "msg": format!("Missing authorization {auth}") });
    let answer = match got.url.as_str() {
        "/api/common/accounts/current" if auth == TOKEN => {
            json!({ "code": 200, "data": { "id": 42, "nickname": "Ada" } })
        }
        "/api/user/device/list" if auth == format!("Bearer {TOKEN}") => list,
        "/api/oauth2/revoke" => json!({ "code": 200 }),
        _ => refusal,
    };
    (200, answer.to_string())
}

fn two() -> Value {
    json!({ "code": 200, "msg": "", "data": [
        { "deviceId": "d1", "sn": "SN0001", "name": "Workshop", "online": 1, "ip": "192.0.2.7" },
        { "deviceId": "d2", "sn": "SN0002", "name": "Office", "online": 0 },
        { "deviceId": "d3", "name": "No serial" },
    ] })
}

fn side() -> Printer {
    Printer::start(Box::new(|got, _| answering(got, two())), None)
}

struct Probe {
    session: Arc<Session>,
    answers: Mutex<Vec<String>>,
    opened: Arc<Mutex<Vec<String>>>,
    dir: tempfile::TempDir,
}

impl Probe {
    fn at(base: &str, dir: tempfile::TempDir) -> Self {
        let mut session = Session::with_settings(None, Some(dir.path().to_owned()));
        // The whole question longer than the connecting: a closed port on
        // Windows is refused only after two seconds.
        let timeouts = Timeouts {
            connect: Duration::from_secs(4),
            ask: Duration::from_secs(8),
        };
        session.snapmaker = Snapmaker::with_stand_in(Some(dir.path().to_owned()), base, timeouts);
        let opened: Arc<Mutex<Vec<String>>> = Arc::default();
        let note = opened.clone();
        session.set_snapmaker_window(Arc::new(move |page: &url::Url| {
            note.lock().unwrap().push(page.to_string());
            Ok(())
        }));
        Probe {
            session: Arc::new(session),
            answers: Mutex::default(),
            opened,
            dir,
        }
    }

    fn new(side: &Printer) -> Self {
        Self::at(
            &format!("http://{}", side.address()),
            tempfile::tempdir().unwrap(),
        )
    }

    fn call(&self, name: &str, args: Value) -> Result<Value, String> {
        let answer = self.session.call(name, &args);
        let text = match &answer {
            Ok(value) => value.to_string(),
            Err(error) => error.clone(),
        };
        self.answers.lock().unwrap().push(text);
        answer
    }

    fn ask(&self, name: &str) -> Value {
        self.call(name, json!({})).unwrap()
    }

    fn signed_in(side: &Printer) -> Self {
        let probe = Self::new(side);
        probe.ask("snapmaker_account_sign_in");
        probe.session.snapmaker_token(TOKEN);
        probe
    }

    /// The token kept in the store's file, if it is.
    fn holds_token(&self) -> bool {
        std::fs::read_dir(self.dir.path())
            .unwrap()
            .flatten()
            .filter(|entry| entry.path().is_file())
            .any(|entry| {
                let holds =
                    std::fs::read_to_string(entry.path()).is_ok_and(|text| text.contains(TOKEN));
                assert!(!holds || entry.file_name() == crate::secrets::FILE);
                holds
            })
    }

    /// A project on a U1.
    fn open_u1(&self) {
        let small = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../reference/EdgeSlicer/tests/data/support_corpus/twopart_groups.3mf");
        let id = self.call("project_open", json!({ "path": small })).unwrap()["id"].clone();
        let (vendor, machine) = ("Snapmaker", "Snapmaker U1 (0.4 nozzle)");
        let of = json!({ "vendor": vendor, "machine": machine });
        let presets = self.call("presets", of).unwrap();
        let set = json!({
            "project": id, "source": "presets", "vendor": vendor, "machine": machine,
            "process": presets["processes"][0], "filaments": [presets["filaments"][0]], "initial": true,
        });
        self.call("project_set", set).unwrap();
    }

    fn never_said(&self) {
        for answer in self.answers.lock().unwrap().iter() {
            assert!(!answer.contains(TOKEN), "{answer}");
        }
    }
}

#[test]
fn signing_in_brings_the_name_and_the_printers() {
    let side = side();
    let probe = Probe::new(&side);
    let before = probe.ask("snapmaker_account");
    assert_eq!(before["signed_in"], false);
    assert_eq!(before["phase"], "idle");
    // Nothing is asked before the person signs in.
    probe.ask("snapmaker_account_refresh");
    assert!(side.asked().is_empty());

    let open = probe.ask("snapmaker_account_sign_in");
    assert_eq!(open["phase"], "window");
    let page = format!("http://{}/?from=orca", side.address());
    assert_eq!(*probe.opened.lock().unwrap(), [page]);
    assert!(side.asked().is_empty());

    probe.session.snapmaker_token(TOKEN);
    let after = probe.ask("snapmaker_account");
    assert_eq!(after["signed_in"], true);
    assert_eq!(after["name"], "Ada");
    assert_eq!(after["phase"], "idle");
    assert_eq!(after["said"], Value::Null);
    assert_eq!(
        after["printers"],
        json!([
            { "id": "d1", "name": "Workshop", "sn": "SN0001", "online": true, "by_address": null },
            { "id": "d2", "name": "Office", "sn": "SN0002", "online": false, "by_address": null },
        ])
    );
    assert_eq!(
        side.asked(),
        [
            "GET /api/common/accounts/current",
            "POST /api/user/device/list"
        ]
    );
    let sent: Value = serde_json::from_slice(&side.got()[1].body).unwrap();
    assert!(sent.as_object().unwrap().contains_key("pageIndex"));
    assert!(probe.holds_token());

    // A second token, or one without a window, changes nothing.
    probe.session.snapmaker_token("another");
    assert_eq!(side.asked().len(), 2);

    // Kept over a restart, without asking anything; then asked again.
    let Probe {
        session,
        dir,
        answers,
        ..
    } = probe;
    drop(session);
    let again = Probe::at(&format!("http://{}", side.address()), dir);
    let kept = again.ask("snapmaker_account");
    assert_eq!(kept["name"], "Ada");
    assert_eq!(kept["printers"].as_array().unwrap().len(), 2);
    assert_eq!(side.asked().len(), 2);
    again.ask("snapmaker_account_refresh");
    assert_eq!(side.asked().len(), 3);
    again
        .answers
        .lock()
        .unwrap()
        .extend(answers.into_inner().unwrap());
    again.never_said();
}

#[test]
fn signing_out_leaves_nothing() {
    let side = side();
    let probe = Probe::signed_in(&side);
    assert!(probe.holds_token());
    let out = probe.ask("snapmaker_account_sign_out");
    assert_eq!(out["signed_in"], false);
    assert_eq!(out["printers"], json!([]));
    assert!(!probe.holds_token());
    let kept = std::fs::read_to_string(probe.dir.path().join(FILE)).unwrap();
    assert!(!kept.contains("SN0001") && !kept.contains("Ada"), "{kept}");
    // The service is told, in the body.
    let until = Instant::now() + Duration::from_secs(8);
    while side.asked().len() < 3 && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(20));
    }
    let got = side.got();
    assert_eq!(got[2].url, "/api/oauth2/revoke");
    let form = String::from_utf8_lossy(&got[2].body).into_owned();
    assert_eq!(form, format!("token={TOKEN}"));
    probe.ask("snapmaker_account_refresh");
    assert_eq!(side.asked().len(), 3);
    probe.never_said();
}

#[test]
fn a_token_that_is_refused_signs_nobody_in() {
    let side = side();
    let probe = Probe::new(&side);
    probe.ask("snapmaker_account_sign_in");
    probe.session.snapmaker_token("stolen");
    let after = probe.ask("snapmaker_account");
    assert_eq!(after["signed_in"], false);
    assert_eq!(after["phase"], "idle");
    assert_eq!(after["said"], REFUSED);
    let asked = side.asked();
    assert_eq!(asked, ["GET /api/common/accounts/current"]);
    // The window closed without a token is no failure.
    probe.ask("snapmaker_account_sign_in");
    probe.session.snapmaker_refused("accounts.example.com");
    // Not while the window is open: the sign-in may do without that site.
    assert_eq!(probe.ask("snapmaker_account")["said"], Value::Null);
    probe.session.snapmaker_window_closed();
    let closed = probe.ask("snapmaker_account");
    assert_eq!(closed["phase"], "idle");
    let said = closed["said"].as_str().unwrap();
    assert!(said.contains("accounts.example.com"), "{said}");
    probe.ask("snapmaker_account_sign_in");
    probe.session.snapmaker_window_closed();
    assert_eq!(probe.ask("snapmaker_account")["said"], Value::Null);
}

#[test]
fn a_service_that_is_not_there_is_said() {
    // A port nothing listens on any more.
    let base = {
        let side = side();
        format!("http://{}", side.address())
    };
    std::thread::sleep(Duration::from_millis(200));
    let probe = Probe::at(&base, tempfile::tempdir().unwrap());
    probe.ask("snapmaker_account_sign_in");
    probe.session.snapmaker_token(TOKEN);
    let after = probe.ask("snapmaker_account");
    assert_eq!(after["said"], UNREACHED);
    assert!(!probe.holds_token());
    probe.never_said();
}

#[test]
fn an_ended_session_signs_out_and_says_so() {
    let ended: Arc<Mutex<Value>> = Arc::new(Mutex::new(two()));
    let list = ended.clone();
    let script: Box<Script> = Box::new(move |got, _| answering(got, list.lock().unwrap().clone()));
    let side = Printer::start(script, None);
    let probe = Probe::signed_in(&side);
    // Trouble of another kind: still signed in, none known to be online.
    *ended.lock().unwrap() = json!({ "code": 500123, "msg": format!("no {TOKEN}") });
    let trouble = probe.ask("snapmaker_account_refresh");
    assert_eq!(trouble["signed_in"], true);
    assert_eq!(
        trouble["said"],
        "Snapmaker's service refused (500123): no ***"
    );
    assert_eq!(trouble["printers"][0]["online"], false);

    *ended.lock().unwrap() = json!({ "code": 100110, "msg": "expired" });
    let over = probe.ask("snapmaker_account_refresh");
    assert_eq!(over["signed_in"], false);
    assert_eq!(
        over["said"],
        "Login information expired. Please login again."
    );
    assert!(!probe.holds_token());
    probe.never_said();
}

#[test]
fn the_regions_are_kept_apart() {
    let side = side();
    let probe = Probe::new(&side);
    let args = json!({ "region": "china" });
    let open = probe.call("snapmaker_account_sign_in", args).unwrap();
    assert_eq!(open["region"], "china");
    probe.session.snapmaker_token(TOKEN);
    assert_eq!(probe.ask("snapmaker_account")["signed_in"], true);
    // The list edited to another region: the token of China's stays.
    let file = probe.dir.path().join(FILE);
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, text.replace("china", "global")).unwrap();
    let asked = side.asked().len();
    let again = Probe::at(&format!("http://{}", side.address()), probe.dir);
    let after = again.ask("snapmaker_account_refresh");
    assert_eq!(after["signed_in"], false);
    assert_eq!(side.asked().len(), asked);
    assert!(
        again
            .call("snapmaker_account_sign_in", json!({ "region": "mars" }))
            .is_err()
    );
}

/// One question of the browser's: the answer's first line and its
/// `Location`, and the whole.
fn browse(address: &str) -> (String, String) {
    use std::io::{Read, Write};
    let url = url::Url::parse(address).unwrap();
    let port = url.port().unwrap();
    let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    let target = &url[url::Position::BeforePath..];
    write!(
        stream,
        "GET {target} HTTP/1.1\r\nHost: localhost:{port}\r\n\r\n"
    )
    .unwrap();
    let mut text = String::new();
    stream.read_to_string(&mut text).unwrap();
    let location = (text.lines())
        .find_map(|line| line.strip_prefix("Location: "))
        .unwrap_or_default()
        .to_owned();
    (location, text)
}

/// The system's browser signs in and brings the token to the one address
/// it was given; the window is not opened.
#[test]
fn the_browser_brings_the_token_back() {
    let side = side();
    let probe = Probe::new(&side);
    let opened: Arc<Mutex<Vec<url::Url>>> = Arc::default();
    let (noted, session) = (opened.clone(), Arc::downgrade(&probe.session));
    probe
        .session
        .set_snapmaker_browser(Arc::new(move |page: &url::Url| {
            let page = session.upgrade().unwrap().snapmaker_browser_page(page)?;
            noted.lock().unwrap().push(page);
            Ok(())
        }));
    let waiting = probe.ask("snapmaker_account_sign_in");
    assert_eq!(
        (&waiting["phase"], &waiting["browser"]),
        (&json!("window"), &json!(true))
    );
    assert!(probe.opened.lock().unwrap().is_empty(), "no window");
    // Asked again: the same address, in the browser once more.
    probe.ask("snapmaker_account_sign_in");
    let pages = opened.lock().unwrap().clone();
    assert_eq!(pages.len(), 2);
    assert_eq!(pages[0], pages[1]);
    let back = (pages[0].query_pairs())
        .find(|(key, _)| key == "redirect")
        .map(|(_, back)| back.into_owned())
        .unwrap();
    assert!(back.starts_with("http://localhost:"), "{back}");
    // Another path, or one without a token, is nobody's sign-in.
    let root = &back[..back.rfind('/').unwrap()];
    for wrong in [
        format!("{root}/?token={TOKEN}"),
        format!("{root}/x?token={TOKEN}"),
        back.clone(),
    ] {
        assert!(browse(&wrong).1.starts_with("HTTP/1.1 404"), "{wrong}");
    }
    assert_eq!(probe.ask("snapmaker_account")["signed_in"], false);
    // The browser is sent on, away from the address with the token.
    let (location, answer) = browse(&format!("{back}?token={TOKEN}"));
    assert!(answer.starts_with("HTTP/1.1 303"), "{answer}");
    assert!(!answer.contains(TOKEN));
    let (_, page) = browse(&format!("{root}{location}"));
    assert!(
        page.contains("signed in to your Snapmaker account"),
        "{page}"
    );
    let after = probe.ask("snapmaker_account");
    assert_eq!(after["signed_in"], true, "{after}");
    assert_eq!(
        (&after["phase"], &after["browser"]),
        (&json!("idle"), &json!(false))
    );
    assert!(probe.holds_token());
}

/// The app's own window where it is asked for, for China's account, and
/// where no browser opens.
#[test]
fn the_window_stands_in_for_the_browser() {
    let side = side();
    let probe = Probe::new(&side);
    let session = Arc::downgrade(&probe.session);
    let windows = || probe.opened.lock().unwrap().len();
    probe
        .session
        .set_snapmaker_browser(Arc::new(move |page: &url::Url| {
            (session.upgrade().unwrap().snapmaker_browser_page(page)).map(|_| ())
        }));
    assert_eq!(probe.ask("snapmaker_account_sign_in")["browser"], true);
    let window = probe
        .call("snapmaker_account_sign_in", json!({ "window": true }))
        .unwrap();
    assert_eq!(
        (&window["phase"], &window["browser"]),
        (&json!("window"), &json!(false))
    );
    assert_eq!(windows(), 1);
    probe.session.snapmaker_window_closed();
    let china = probe
        .call("snapmaker_account_sign_in", json!({ "region": "china" }))
        .unwrap();
    assert_eq!(china["browser"], false);
    assert_eq!(windows(), 2);
    probe.session.snapmaker_window_closed();
    probe
        .session
        .set_snapmaker_browser(Arc::new(|_: &url::Url| Err("none".into())));
    let none = probe
        .call("snapmaker_account_sign_in", json!({ "region": "global" }))
        .unwrap();
    assert_eq!(
        (&none["phase"], &none["browser"]),
        (&json!("window"), &json!(false))
    );
    assert_eq!(windows(), 3);
}

#[test]
fn a_browser_cannot_sign_in() {
    let session = Arc::new(Session::new(None));
    let status = session.call("snapmaker_account", &json!({})).unwrap();
    assert_eq!(status["can_sign_in"], false);
    assert!(
        session
            .call("snapmaker_account_sign_in", &json!({}))
            .is_err()
    );
}

/// A U1 of the account that was also added by its address is said to be.
#[test]
fn a_printer_added_by_its_address_is_told_apart() {
    let side = side();
    let probe = Probe::signed_in(&side);
    probe.open_u1();
    let host = json!({ "host_type": "octoprint", "print_host": "http://192.0.2.7", "name": "By the window" });
    probe.call("print_host_set", host).unwrap();
    let status = probe.ask("snapmaker_account");
    assert_eq!(status["for_u1"], true);
    assert_eq!(status["printers"][0]["by_address"], "By the window");
    assert_eq!(status["printers"][1]["by_address"], Value::Null);
}

// ---- status and control through the account's broker ----

/// The two printers of `two`, the first a U1 on the stand-in for one on the
/// local network (`hosts::mock::u1`), reached through a broker; the second
/// silent.
struct Cloud {
    probe: Probe,
    broker: Broker,
    u1: Printer,
    /// What that U1 holds and was told.
    kept: Arc<Mutex<U1State>>,
    side: Printer,
    /// The service takes the token no more.
    over: Arc<Mutex<bool>>,
    /// The U1's side of a sending.
    far: Arc<Mutex<FarSide>>,
}

/// What the U1 answers to the calls it has only through the account, and
/// what it was told.
struct FarSide {
    firmware: &'static str,
    answer: Value,
    orders: Vec<(String, Value)>,
    /// How the storage answers a `PUT` whose address ends so.
    storage: (&'static str, u16),
}

fn cloud() -> Cloud {
    cloud_with(U1Setup::default())
}

fn cloud_with(setup: U1Setup) -> Cloud {
    let far = Arc::new(Mutex::new(FarSide {
        firmware: "1.3.0",
        answer: json!({ "state": "success" }),
        orders: Vec::new(),
        storage: ("", 200),
    }));
    let (printer_side, storage) = (far.clone(), far.clone());
    let (u1, kept) = u1(setup);
    let connection = Connection {
        print_host: u1.address(),
        ..Connection::default()
    };
    let timeouts = crate::hosts::Timeouts::default();
    let http = Http::new(&connection, timeouts).unwrap();
    // JSON-RPC back into the HTTP call it is.
    let broker = Broker::start(
        crate::snapmaker::mock::HOST,
        Arc::new(move |serial, request| {
            if serial != "SN0001" {
                return None;
            }
            let params = &request["params"];
            let method = request["method"].as_str()?;
            let mut far = printer_side.lock().unwrap();
            if method == "machine.system_info" {
                let info = json!({ "product_info": { "firmware_version": far.firmware } });
                return Some(json!({ "result": { "system_info": info } }));
            }
            if ["server.files.start_cloud_print", "server.files.pull"].contains(&method) {
                far.orders.push((method.into(), params.clone()));
                return Some(json!({ "result": far.answer }));
            }
            drop(far);
            // Its files, which it names otherwise than its HTTP side.
            match method {
                "server.files.list_page" => {
                    assert_eq!(params["root"], "gcodes");
                    let list = http.get("server/files/list?root=gcodes").unwrap().json()?;
                    let all = list["result"].as_array()?.clone();
                    let rows = params["files_per_page"].as_u64()? as usize;
                    let from = params["page_number"].as_u64()? as usize * rows;
                    let some: Vec<Value> = all.into_iter().skip(from).take(rows).collect();
                    return Some(json!({ "result": { "files": some } }));
                }
                "server.files.thumbnails_base64" => {
                    let stem = params["path"].as_str()?.strip_suffix(".gcode")?;
                    let picture = format!("server/files/gcodes/.thumbs/{stem}-300x300.png");
                    let (_, bytes) = http
                        .get_bytes(&crate::hosts::snapmaker::encode(&picture, true), 1 << 20)
                        .unwrap();
                    let data = crate::hosts::base64(&bytes);
                    return Some(
                        json!({ "result": { "data": data, "width": 300, "height": 300 } }),
                    );
                }
                "server.files.delete_file" => {
                    let path = params["path"].as_str()?;
                    let answer = http
                        .delete(&crate::hosts::snapmaker::encode(
                            &format!("server/files/{path}"),
                            true,
                        ))
                        .unwrap();
                    return Some(match answer.ok() {
                        true => json!({ "result": { "action": "delete_file" } }),
                        false => {
                            json!({ "error": { "code": 404, "message": "File does not exist" } })
                        }
                    });
                }
                _ => {}
            }
            let fields = params.get("objects").unwrap_or(params).as_object();
            let query: Vec<String> = (fields.into_iter().flatten())
                .map(|(key, value)| {
                    let value = match value {
                        Value::Null => String::new(),
                        Value::Array(all) => {
                            let all: Vec<&str> = all.iter().filter_map(Value::as_str).collect();
                            format!("={}", all.join(","))
                        }
                        value => format!(
                            "={}",
                            crate::hosts::snapmaker::encode(value.as_str()?, false)
                        ),
                    };
                    Some(crate::hosts::snapmaker::encode(key, false) + &value)
                })
                .collect::<Option<_>>()?;
            let path = format!("{}?{}", method.replace('.', "/"), query.join("&"));
            let reads = method.contains("objects") || method.contains("metadata");
            let answer = if reads {
                http.get(&path)
            } else {
                http.post_empty(&path, http.timeouts.ask)
            }
            .unwrap();
            let body = answer.json()?;
            Some(match body.get("result") {
                Some(result) => json!({ "result": result }),
                None => json!({ "error": { "code": 400, "message": body.to_string() } }),
            })
        }),
    );
    let over: Arc<Mutex<bool>> = Arc::default();
    let (pass, ended) = (broker.pass(), over.clone());
    let closed = broker.closed.clone();
    (closed.lock().unwrap()).extend(["SN0001".to_owned(), "SN0002".to_owned()]);
    let side = Printer::start(
        Box::new(move |got, _| {
            if *ended.lock().unwrap() {
                return (200, json!({ "code": 401 }).to_string());
            }
            let auth = got.header("Authorization").unwrap_or_default();
            if got.url == "/api/user/device/getMqttCert" && auth == format!("Bearer {TOKEN}") {
                return (200, json!({ "code": 200, "data": pass }).to_string());
            }
            for (id, sn) in [("d1", "SN0001"), ("d2", "SN0002")] {
                let ask = format!("/api/user/device/checkAuth?deviceId={id}&certId=app-42&sn={sn}");
                if got.method == "GET" && got.url == ask && auth == format!("Bearer {TOKEN}") {
                    closed.lock().unwrap().remove(sn);
                    return (200, json!({ "code": 200 }).to_string());
                }
            }
            if let Some(answer) = storing(got, storage.lock().unwrap().storage) {
                return answer;
            }
            answering(got, two())
        }),
        None,
    );
    let mut probe = Probe::new(&side);
    let session = Arc::get_mut(&mut probe.session).unwrap();
    session.snapmaker.trust = broker.trust.clone();
    lock(&session.snapmaker.state).broker = Arc::new(crate::snapmaker::broker::Broker::trusting(
        broker.trust.clone(),
    ));
    session.hosts.timeouts.ask = Duration::from_secs(3);
    probe.ask("snapmaker_account_sign_in");
    probe.session.snapmaker_token(TOKEN);
    probe.open_u1();
    Cloud {
        probe,
        broker,
        u1,
        kept,
        side,
        over,
        far,
    }
}

/// The service's uploads and its storage, both on the stand-in.
fn storing(got: &Got, storage: (&str, u16)) -> Option<(u16, String)> {
    if got.method == "PUT" {
        let refused = !storage.0.is_empty() && got.url.ends_with(storage.0);
        return Some((if refused { storage.1 } else { 200 }, String::new()));
    }
    let what = got.url.strip_prefix("/api/user/device/upload/")?;
    let at = format!("http://{}/store", got.header("Host")?);
    let body: Value = serde_json::from_slice(&got.body).ok()?;
    let data = match what {
        "create" => match body["uploadParts"].as_array() {
            None => json!({ "url": format!("{at}/whole?{SIGNED}"), "method": "PUT" }),
            Some(parts) => {
                let parts = parts.iter().map(
                    |part| json!({ "partNumber": part["partNumber"], "url": format!("{at}/part{}", part["partNumber"]) }),
                );
                json!({ "uploadId": "up-1", "method": "PUT", "uploadParts": parts.collect::<Vec<_>>() })
            }
        },
        "completed" => json!({ "url": format!("{at}/plate.gcode?{SIGNED}") }),
        _ => Value::Null,
    };
    Some((200, json!({ "code": 200, "data": data }).to_string()))
}

const SIGNED: &str = "sign=s1gned";

impl Cloud {
    fn asked(&self, path: &str) -> usize {
        (self.side.asked().iter())
            .filter(|asked| asked.contains(path))
            .count()
    }

    /// The project's plate sliced and sent to the account's first printer:
    /// what the queue says of it at the end.
    fn sent(&self, start: bool, options: Value) -> Result<Value, String> {
        let ask = |name: &str, args: Value| self.probe.call(name, args);
        ask("slice", json!({}))?;
        while ask("status", json!({}))?["state"] == "slicing" {
            std::thread::sleep(Duration::from_millis(5));
        }
        ask(
            "print_send",
            json!({ "device": "snapmaker:d1", "name": "plate.gcode", "start": start, "options": options }),
        )?;
        loop {
            let queue = ask("print_queue", json!({}))?;
            if queue["busy"] == false {
                return Ok(queue["jobs"][0].clone());
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn orders(&self) -> Vec<(String, Value)> {
        self.far.lock().unwrap().orders.clone()
    }

    /// What the service was asked of uploads, and what was stored.
    fn uploads(&self) -> Vec<Got> {
        let got = self.side.got().into_iter();
        got.filter(|got| got.method == "PUT" || got.url.contains("/upload/"))
            .collect()
    }

    /// The commands the U1 itself was given.
    fn told(&self) -> Vec<String> {
        (self.u1.asked().into_iter())
            .filter(|asked| asked.starts_with("POST"))
            .collect()
    }
}

/// What the page is told of a U1 is the same through the account as on the
/// local network, and so is what the U1 is told.
#[test]
fn a_u1_of_the_account_is_read_and_told_as_one_on_the_local_network() {
    let cloud = cloud();
    let probe = &cloud.probe;
    let far = json!({ "device": "snapmaker:d1" });
    // Nothing is asked of the broker's address until a printer is looked at.
    assert_eq!(cloud.asked("getMqttCert"), 0);
    let info = probe.call("device_info", far.clone()).unwrap();
    assert_eq!(
        info,
        json!({ "native": true, "family": "u1", "printer": "Workshop" })
    );
    let mut there = probe.call("device_read", far.clone()).unwrap();
    assert_eq!(there["printer"], "Workshop", "{there}");
    let host =
        json!({ "host_type": "octoprint", "print_host": cloud.u1.address(), "name": "Near" });
    probe.call("print_host_set", host).unwrap();
    let mut here = probe.call("device_read", json!({})).unwrap();
    assert_eq!(here["printer"], "Near", "{here}");
    assert_eq!(here["caps"]["timelapse"], true, "{here}");
    assert_eq!(there["caps"]["timelapse"], false, "{there}");
    // The camera is the printer's own page there, where it has one; its
    // films are played from its address.
    for read in [&mut here, &mut there] {
        read["printer"].take();
        for camera in ["camera", "camera_page", "camera_frames", "timelapse"] {
            read["caps"][camera].take();
        }
        read["reading"]["camera"].take();
    }
    assert_eq!(here["reading"]["state"], there["reading"]["state"]);
    assert_eq!(here, there);

    // A command: asked about first, and not sent; then sent once.
    let mut told = json!({ "action": "temperature", "heater": "heater_bed", "target": 60 });
    let near = probe.call("device_command", told.clone()).unwrap();
    told["device"] = far["device"].clone();
    let asked = probe.call("device_command", told.clone()).unwrap();
    assert_eq!(
        asked.to_string().replace("Workshop", "Near"),
        near.to_string()
    );
    assert_eq!(cloud.told(), Vec::<String>::new());
    told["confirmed"] = json!(true);
    probe.call("device_command", told).unwrap();
    assert_eq!(cloud.told().len(), 1);
    assert_eq!(cloud.asked("getMqttCert"), 1);
    assert_eq!(cloud.asked("checkAuth"), 1);
    assert_eq!(
        cloud
            .broker
            .connections
            .load(std::sync::atomic::Ordering::Relaxed),
        1
    );
    probe.never_said();
    for answer in probe.answers.lock().unwrap().iter() {
        assert!(!answer.contains("PRIVATE KEY") && !answer.contains("app-42"));
    }
}

#[test]
fn a_printer_that_is_offline_or_not_the_accounts_is_said() {
    let cloud = cloud();
    let read = |device: &str| {
        let device = json!({ "device": device });
        cloud.probe.call("device_read", device).unwrap()
    };
    let silent = read("snapmaker:d2");
    assert_eq!(silent["online"], false);
    let said = silent["error"].as_str().unwrap();
    assert!(said.contains("did not answer"), "{said}");
    let other = read("snapmaker:d9");
    let said = other["error"].as_str().unwrap();
    assert!(said.contains("not bound"), "{said}");
    // The one that answers is not held up by it.
    assert_eq!(read("snapmaker:d1")["printer"], "Workshop");
}

#[test]
fn signed_out_no_printer_of_the_account_is_reached() {
    let cloud = cloud();
    let far = json!({ "device": "snapmaker:d1" });
    let read = cloud.probe.call("device_read", far.clone()).unwrap();
    assert_eq!(read["printer"], "Workshop");
    let methods = cloud.broker.methods().len();
    // Whoever still holds one of the printers, as a running camera does.
    let (held, _) = cloud.probe.session.snapmaker_printer("d1").unwrap();
    cloud.probe.ask("snapmaker_account_sign_out");
    assert!(held.get("printer/objects/list").is_err());
    let read = cloud.probe.call("device_read", far).unwrap();
    assert_eq!(read["online"], false);
    assert_eq!(cloud.broker.methods().len(), methods);
}

#[test]
fn a_session_that_ended_is_found_out_when_a_printer_is_asked() {
    let cloud = cloud();
    *cloud.over.lock().unwrap() = true;
    let far = json!({ "device": "snapmaker:d1" });
    let read = cloud.probe.call("device_read", far).unwrap();
    assert_eq!(
        read["error"],
        "Login information expired. Please login again."
    );
    let after = cloud.probe.ask("snapmaker_account");
    assert_eq!(after["signed_in"], false);
    assert_eq!(
        after["said"],
        "Login information expired. Please login again."
    );
    assert!(!cloud.probe.holds_token());
}

// ---- sending a print ----

fn body(got: &Got) -> Value {
    serde_json::from_slice(&got.body).unwrap()
}

fn checksum(bytes: &[u8]) -> String {
    crate::hosts::base64(ring::digest::digest(&ring::digest::SHA256, bytes).as_ref())
}

/// The file goes to the service's storage and the printer is told where it
/// is, on which toolheads and with which preferences.
#[test]
fn a_plate_is_sent_through_the_account_and_started() {
    let cloud = cloud();
    let far = json!({ "device": "snapmaker:d1" });
    let info = cloud.probe.call("print_host", far.clone()).unwrap();
    assert_eq!(
        (&info["device"], &info["target"]),
        (&json!("snapmaker:d1"), &json!("Workshop"))
    );
    for (key, is) in [
        ("can_send", true),
        ("can_start", true),
        ("toolheads", true),
        ("account", true),
        ("storage", true),
        ("multiace", false),
    ] {
        assert_eq!(info[key], is, "{key}");
    }
    let options = json!({ "force": true, "bed_level": true, "time_lapse": true });
    cloud.probe.session.keeps_copies();
    let job = cloud.sent(true, options).unwrap();
    assert_eq!(job["said"], "Completed", "{job}");
    assert_eq!(job["progress"], 100);
    let sends = cloud.probe.session.sends();
    assert_eq!(sends.len(), 1);
    let (entry, copy) = &sends[0];
    assert_eq!(
        (&*entry.connection, &*entry.printer),
        ("snapmaker_cloud", "Workshop")
    );
    let heads = cloud.probe.call("printer_toolheads", far).unwrap();
    assert_eq!(heads["unloads"], false);

    let uploads = cloud.uploads();
    let urls: Vec<&str> = uploads.iter().map(|got| got.url.as_str()).collect();
    let whole = format!("/store/whole?{SIGNED}");
    assert_eq!(
        urls,
        [
            "/api/user/device/upload/create",
            whole.as_str(),
            "/api/user/device/upload/completed"
        ]
    );
    let file = &uploads[1];
    let sum = checksum(&file.body);
    assert!(String::from_utf8_lossy(&file.body).contains("G1 "));
    assert_eq!(copy.as_ref(), Some(&file.body));
    assert_eq!(file.header("x-amz-checksum-sha256"), Some(sum.as_str()));
    // Nothing of the account goes to the storage.
    assert_eq!(file.header("Authorization"), None);
    assert_eq!(
        body(&uploads[0]),
        json!({
            "fileName": "plate.gcode", "checkSum": sum, "deviceId": "d1",
            "contentType": "application/octet-stream",
        })
    );
    let table: Vec<Value> = (heads["mapping"].as_array().unwrap().iter().enumerate())
        .filter(|(_, head)| head.as_i64() >= Some(0))
        .map(|(filament, head)| json!([filament, head]))
        .collect();
    assert!(!table.is_empty());
    let orders = cloud.orders();
    assert_eq!(orders.len(), 1);
    assert_eq!(orders[0].0, "server.files.start_cloud_print");
    let order = &orders[0].1;
    assert_eq!(
        *order,
        json!({
            "type": "gcode", "url": order["url"], "auto_start": true,
            "checksum": sum, "size": file.body.len(),
            "options": { "map_table": table, "bed_level": 1, "flow_calibrate": 0, "time_lapse_camera": 1 },
        })
    );
    assert!(
        order["url"]
            .as_str()
            .unwrap()
            .contains("/store/plate.gcode?")
    );
    // Neither the token nor an address that is as good as one is told.
    cloud.probe.never_said();
    let answers = cloud.probe.answers.lock().unwrap();
    assert!(!answers.iter().any(|answer| answer.contains(SIGNED)));
}

/// Older firmware has the toolheads and the preferences as the G-code a U1
/// on the local network has them, then the file.
#[test]
fn older_firmware_is_told_as_on_the_local_network() {
    let cloud = cloud();
    cloud.far.lock().unwrap().firmware = "1.2.9";
    let options = json!({ "force": true, "bed_level": true, "unload_at_end": true });
    let job = cloud.sent(true, options).unwrap();
    assert_eq!(job["said"], "Completed", "{job}");
    let far = json!({ "device": "snapmaker:d1" });
    let heads = cloud.probe.call("printer_toolheads", far).unwrap();
    assert_eq!(heads["unloads"], true);
    let mapping: Vec<i32> = serde_json::from_value(heads["mapping"].clone()).unwrap();
    let preferences = crate::hosts::snapmaker::Preferences {
        bed_level: true,
        flow_calibrate: false,
        time_lapse: false,
    };
    let script = crate::hosts::snapmaker::mapping_script(&mapping, preferences, true);
    let script = crate::hosts::snapmaker::encode(&script, false);
    let told = cloud.told();
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].ends_with(&format!("script={script}")), "{told:?}");
    let orders = cloud.orders();
    assert_eq!(orders.len(), 1);
    assert_eq!(orders[0].0, "server.files.pull");
    assert_eq!(orders[0].1["auto_start"], true);
    assert_eq!(orders[0].1.get("options"), None);
}

#[test]
fn a_plate_only_uploaded_starts_nothing() {
    let cloud = cloud();
    let job = cloud.sent(false, json!({})).unwrap();
    assert_eq!(job["said"], "Completed", "{job}");
    let orders = cloud.orders();
    assert_eq!(orders[0].1["auto_start"], false);
    assert_eq!(orders[0].1.get("options"), None);
    assert_eq!(cloud.told(), Vec::<String>::new());
}

/// What cannot be is said, and nothing is sent.
#[test]
fn a_sending_that_cannot_be_is_refused_before_anything_is_sent() {
    let new = cloud();
    let unload = json!({ "force": true, "unload_at_end": true });
    let why = new.sent(true, unload).unwrap_err();
    assert!(why.contains("unload"), "{why}");
    assert!(new.uploads().is_empty());

    let busy = cloud_with(U1Setup {
        state: "printing",
        ..U1Setup::default()
    });
    let job = busy.sent(true, json!({ "force": true })).unwrap();
    assert_eq!(job["state"], "error", "{job}");
    assert!(busy.uploads().is_empty());

    // Signed out, the printer is the account's no more.
    new.probe.ask("snapmaker_account_sign_out");
    assert!(new.sent(false, json!({})).is_err());
    assert!(new.uploads().is_empty() && new.orders().is_empty());
}

/// A storage or a printer that refuses the file is said.
#[test]
fn a_refused_file_is_said() {
    let cloud = cloud();
    cloud.far.lock().unwrap().storage = (SIGNED, 403);
    let job = cloud.sent(false, json!({})).unwrap();
    assert_eq!(job["state"], "error");
    let said = job["message"].as_str().unwrap();
    assert!(said.contains("403") && !said.contains(SIGNED), "{said}");
    assert!(cloud.orders().is_empty());

    let cloud = self::cloud();
    cloud.far.lock().unwrap().answer = json!({ "state": "error", "message": "disk full" });
    let job = cloud.sent(false, json!({})).unwrap();
    assert_eq!(job["state"], "error");
    assert!(job["message"].as_str().unwrap().contains("disk full"));
}

/// A long file goes in parts; where one cannot be stored, the upload is
/// called off and the printer told nothing.
#[test]
fn a_long_file_goes_in_parts() {
    use crate::hosts::{Host, Options, Progress, Upload};
    let cloud = cloud();
    let host = cloud.probe.session.snapmaker_host("d1").unwrap();
    let size = 5 * 1024 * 1024 + 1000;
    let upload = Upload {
        name: "long.gcode".into(),
        data: crate::hosts::mock::gcode(size),
        start: false,
        options: Options::default(),
    };
    let progress = Progress::default();
    host.upload(&upload, &progress).unwrap();
    assert_eq!(
        progress.sent.load(std::sync::atomic::Ordering::Relaxed),
        size as u64
    );
    let uploads = cloud.uploads();
    assert_eq!(uploads.len(), 4);
    let (one, two) = (&uploads[1].body, &uploads[2].body);
    assert_eq!((one.len(), two.len()), (size - 1000, 1000));
    assert!([one.as_slice(), two].concat() == *upload.data);
    let created = body(&uploads[0]);
    assert_eq!(created["checkSum"], checksum(&upload.data));
    assert_eq!(
        created["uploadParts"],
        json!([
            { "partNumber": 1, "checkSum": checksum(one) },
            { "partNumber": 2, "checkSum": checksum(two) },
        ])
    );
    let done = body(&uploads[3]);
    assert_eq!(done["uploadId"], "up-1");
    assert_eq!(done["uploadParts"][1]["etag"], "");
    assert_eq!(cloud.orders()[0].1["checksum"], checksum(&upload.data));

    cloud.far.lock().unwrap().storage = ("part2", 403);
    assert!(host.upload(&upload, &Progress::default()).is_err());
    let last = cloud.uploads().pop().unwrap();
    assert_eq!(last.url, "/api/user/device/upload/cancel");
    assert_eq!(body(&last), json!({ "uploadId": "up-1" }));
    assert_eq!(cloud.orders().len(), 1);
}

/// "Storage" and "Files" of a U1 of the account: what is there by its
/// address, listed, shown, printed and deleted through the account.
#[test]
fn the_files_of_a_u1_of_the_account_are_those_by_its_address() {
    let cloud = cloud();
    let probe = &cloud.probe;
    // More than one page of them.
    (cloud.kept.lock().unwrap().files).extend((0..130).map(|at| (format!("part {at}.gcode"), 900)));
    let far = |args: Value| {
        let mut args = args;
        args["device"] = json!("snapmaker:d1");
        args
    };
    let there = probe.call("printer_files", far(json!({}))).unwrap();
    let there = there["files"].as_array().unwrap().clone();
    let host =
        json!({ "host_type": "octoprint", "print_host": cloud.u1.address(), "name": "Near" });
    probe.call("print_host_set", host).unwrap();
    let here = probe.call("printer_files", json!({})).unwrap();
    let here = here["files"].as_array().unwrap().clone();
    let names = |files: &[Value]| -> Vec<String> {
        files.iter().map(|file| file["name"].to_string()).collect()
    };
    assert!(there.len() >= 130, "{}", there.len());
    assert_eq!(names(&there), names(&here));
    // The newest are described, and shown by their own name.
    for (one, same) in there.iter().zip(&here).take(40) {
        assert_eq!(one["print_time"], same["print_time"]);
        assert_eq!(one["print_time"], 1200);
        assert_eq!(one["thumbnail"], one["name"]);
    }
    assert_eq!(there[60]["print_time"], Value::Null);

    let newest = there[0]["name"].clone();
    let picture =
        |args: Value| probe.call("printer_file_thumbnail", args).unwrap()["picture"].clone();
    let shown = picture(far(json!({ "path": newest })));
    assert!(
        shown
            .as_str()
            .unwrap()
            .starts_with("data:image/png;base64,")
    );
    assert_eq!(shown, picture(json!({ "path": here[0]["thumbnail"] })));

    // Printed only once it was asked about, and then once.
    let file = far(json!({ "name": newest }));
    assert!(probe.call("printer_file_print", file.clone()).is_err());
    let check = probe.call("printer_file_check", file.clone()).unwrap();
    assert_eq!(check["busy"], false, "{check}");
    probe.call("printer_file_print", file).unwrap();
    let started = |asked: &&String| asked.contains("/printer/print/start?filename=part");
    let asked = cloud.u1.asked();
    assert_eq!(asked.iter().filter(started).count(), 1);

    let old = far(json!({ "name": there[129]["name"] }));
    let gone = probe.call("printer_file_delete", old.clone()).unwrap();
    assert_eq!(gone["gone"], false);
    let refused = probe.call("printer_file_delete", old).unwrap_err();
    assert!(refused.contains("File does not exist"), "{refused}");
    let after = probe.call("printer_files", far(json!({}))).unwrap();
    assert_eq!(after["files"].as_array().unwrap().len(), there.len() - 1);
    for bad in ["../x.gcode", "/x.gcode"] {
        let bad = far(json!({ "name": bad }));
        assert!(probe.call("printer_file_delete", bad).is_err());
    }
}
