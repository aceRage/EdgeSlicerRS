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
    mock::{Got, Printer, Script, U1Setup, u1},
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
    let said = probe.ask("snapmaker_account");
    assert!(
        said["said"]
            .as_str()
            .unwrap()
            .contains("accounts.example.com")
    );
    probe.session.snapmaker_window_closed();
    assert_eq!(probe.ask("snapmaker_account")["phase"], "idle");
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
    side: Printer,
    /// The service takes the token no more.
    over: Arc<Mutex<bool>>,
}

fn cloud() -> Cloud {
    let (u1, _) = u1(U1Setup::default());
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
            let method = request["method"].as_str()?;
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
    let side = Printer::start(
        Box::new(move |got, _| {
            if *ended.lock().unwrap() {
                return (200, json!({ "code": 401 }).to_string());
            }
            let auth = got.header("Authorization").unwrap_or_default();
            if got.url == "/api/user/device/getMqttCert" && auth == format!("Bearer {TOKEN}") {
                return (200, json!({ "code": 200, "data": pass }).to_string());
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
        side,
        over,
    }
}

impl Cloud {
    fn asked(&self, path: &str) -> usize {
        (self.side.asked().iter())
            .filter(|asked| asked.contains(path))
            .count()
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
    // The camera is the printer's own page there, where it has one.
    for read in [&mut here, &mut there] {
        read["printer"].take();
        for camera in ["camera", "camera_page", "camera_frames"] {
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
