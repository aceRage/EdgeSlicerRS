//! A printer over the broker, against one on 127.0.0.1 (`super::super::mock`).

use super::*;
use crate::snapmaker::mock;

const SERIAL: &str = "SN0001";

fn times() -> Times {
    Times {
        connect: Duration::from_secs(8),
        unused: Duration::from_secs(20),
        again: Duration::from_millis(100),
        first: Duration::from_secs(8),
    }
}

fn answering() -> Arc<mock::Answers> {
    Arc::new(|serial, request| match request["method"].as_str()? {
        "printer.info" => Some(json!({ "result": { "serial": serial } })),
        "none.such" => Some(json!({ "error": { "code": -32601, "message": "Method not found" } })),
        "refused" => Some(json!({ "error": { "code": 400, "message": "too hot" } })),
        _ => None,
    })
}

fn printer(mock: &mock::Broker, trust: Trust, times: Times, serial: &str) -> Printer {
    let pass = Pass::read(&mock.pass()).unwrap();
    Printer {
        broker: Arc::new(Broker::with(trust, times)),
        source: Arc::new(move || Ok(pass.clone())),
        allow: Arc::new(|_| Ok(())),
        serial: serial.into(),
    }
}

fn ask(printer: &Printer, method: &str) -> Result<Value, Failure> {
    printer.ask(method, &json!({ "a": 1 }), Duration::from_secs(8))
}

#[test]
fn a_printer_answers_over_the_broker() {
    let mock = mock::Broker::start(mock::HOST, answering());
    let printer = printer(&mock, mock.trust.clone(), times(), SERIAL);
    let serial = json!({ "serial": SERIAL });
    assert_eq!(ask(&printer, "printer.info"), Ok(serial.clone()));
    assert_eq!(ask(&printer, "printer.info"), Ok(serial));
    assert_eq!(ask(&printer, "none.such"), Err(Failure::NoSuchMethod));
    let refused = Failure::Error("The printer refused: too hot".into());
    assert_eq!(ask(&printer, "refused"), Err(refused));
    let got = mock.got.lock().unwrap().clone();
    assert_eq!(got[0]["params"], json!({ "a": 1 }));
    assert_eq!(got[0]["jsonrpc"], "2.0");
    assert_ne!(got[0]["id"], got[1]["id"]);
    // The printer's clock is not known at first, and then it is.
    assert_eq!(got[0]["dev_time"], -1);
    let theirs = got[1]["dev_time"].as_i64().unwrap();
    assert!((998..1010).contains(&theirs), "{theirs}");
    assert_eq!(mock.connections.load(Ordering::Relaxed), 1);
}

#[test]
fn a_silent_printer_and_one_not_the_accounts_are_said() {
    let mock = mock::Broker::start(mock::HOST, answering());
    let printer = printer(&mock, mock.trust.clone(), times(), SERIAL);
    assert!(ask(&printer, "printer.info").is_ok());
    let silent = printer.ask("silence", &json!({}), Duration::from_millis(700));
    let Err(Failure::Error(said)) = silent else {
        panic!("{silent:?}");
    };
    assert!(said.contains("did not answer"), "{said}");
    // The connection stands.
    assert!(ask(&printer, "printer.info").is_ok());
    let other = Printer {
        broker: printer.broker.clone(),
        source: printer.source.clone(),
        allow: printer.allow.clone(),
        serial: mock::FORBIDDEN.into(),
    };
    let Err(Failure::Error(said)) = ask(&other, "printer.info") else {
        panic!("heard");
    };
    assert!(said.contains("does not let"), "{said}");
    assert_eq!(mock.connections.load(Ordering::Relaxed), 1);
}

#[test]
fn a_certificate_that_is_not_the_brokers_is_refused() {
    let not_trusted = |mock: &mock::Broker, trust: Trust| {
        let printer = printer(mock, trust, times(), SERIAL);
        let Err(Failure::Error(said)) = ask(&printer, "printer.info") else {
            panic!("trusted");
        };
        assert!(said.contains("not trusted"), "{said}");
        assert_eq!(mock.connections.load(Ordering::Relaxed), 0);
    };
    // From an authority nobody knows.
    let mock = mock::Broker::start(mock::HOST, answering());
    not_trusted(&mock, Trust::default());
    // From a known one, for another name: the reference takes it.
    let other = mock::Broker::start("broker.example.com", answering());
    not_trusted(&other, other.trust.clone());
}

#[test]
fn a_cut_line_is_made_again_and_nothing_is_sent_twice() {
    let mock = mock::Broker::start(mock::HOST, answering());
    let printer = printer(&mock, mock.trust.clone(), times(), SERIAL);
    assert!(ask(&printer, "printer.info").is_ok());
    // Cut while a question is open: said at once, not after its time.
    let began = Instant::now();
    let failed = std::thread::scope(|scope| {
        let asking = scope.spawn(|| printer.ask("silence", &json!({}), Duration::from_secs(30)));
        while mock.got.lock().unwrap().len() < 2 {
            std::thread::sleep(Duration::from_millis(5));
        }
        mock.cut();
        asking.join().unwrap()
    });
    let Err(Failure::Error(said)) = failed else {
        panic!("{failed:?}");
    };
    assert!(said.contains("when the printer was asked"), "{said}");
    assert!(began.elapsed() < Duration::from_secs(15));
    let until = Instant::now() + Duration::from_secs(10);
    while ask(&printer, "printer.info").is_err() {
        assert!(Instant::now() < until, "not made again");
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(mock.methods(), ["printer.info", "silence", "printer.info"]);
    assert_eq!(mock.connections.load(Ordering::Relaxed), 2);
}

#[test]
fn it_is_not_tried_again_at_once_nor_kept_unused() {
    let mock = mock::Broker::start(mock::HOST, answering());
    let asked = Arc::new(AtomicU64::new(0));
    let count = asked.clone();
    let printer = Printer {
        broker: Arc::new(Broker::with(
            mock.trust.clone(),
            Times {
                again: Duration::from_secs(60),
                ..times()
            },
        )),
        source: Arc::new(move || {
            count.fetch_add(1, Ordering::Relaxed);
            Err(Trouble::Said("no pass".into()))
        }),
        allow: Arc::new(|_| Ok(())),
        serial: SERIAL.into(),
    };
    for _ in 0..3 {
        let failed = ask(&printer, "printer.info");
        assert_eq!(failed, Err(Failure::Error("no pass".into())));
    }
    assert_eq!(asked.load(Ordering::Relaxed), 1);

    let short = Times {
        unused: Duration::from_millis(300),
        ..times()
    };
    let printer = super::tests::printer(&mock, mock.trust.clone(), short, SERIAL);
    assert!(ask(&printer, "printer.info").is_ok());
    let link = lock(&printer.broker.now).link.clone().unwrap();
    let until = Instant::now() + Duration::from_secs(10);
    while !link.broken.load(Ordering::Acquire) {
        assert!(Instant::now() < until, "still connected");
        std::thread::sleep(Duration::from_millis(20));
    }
    // Not a failure: asked again, it is there again.
    assert!(ask(&printer, "printer.info").is_ok());
}

#[test]
fn a_pass_is_read_by_either_name() {
    let pass = Pass::read(&json!({
        "ip": "b.example.com", "clientid": "c", "secretId": "C", "secretKey": "K",
        "publishTopics": ["/config", "/request/v2"], "topics": { "subscribe": ["/response"] },
    }))
    .unwrap();
    assert_eq!((pass.host.as_str(), pass.port), ("b.example.com", 8883));
    assert_eq!((pass.cert.as_str(), pass.key.as_str()), ("C", "K"));
    assert_eq!(pass.request, "/request/v2");
    assert_eq!(pass.response, "/response");
    let shown = format!("{pass:?}");
    assert!(
        !shown.contains('K') && !shown.contains("example"),
        "{shown}"
    );
    assert_eq!(Pass::read(&json!({ "endpoint": "b", "cert": "C" })), None);
}

#[test]
fn signed_out_there_is_no_way_back() {
    let mock = mock::Broker::start(mock::HOST, answering());
    let printer = printer(&mock, mock.trust.clone(), times(), SERIAL);
    assert!(ask(&printer, "printer.info").is_ok());
    printer.broker.end();
    assert!(!printer.broker.stands_for(SERIAL));
    for _ in 0..2 {
        assert!(ask(&printer, "printer.info").is_err());
        std::thread::sleep(Duration::from_millis(250));
    }
    assert_eq!(mock.connections.load(Ordering::Relaxed), 1);
    assert_eq!(mock.methods(), ["printer.info"]);
}

/// The broker takes the account, but is not open to a printer until the
/// service was asked for it, on each connection.
#[test]
fn the_broker_is_opened_to_each_printer_on_each_connection() {
    const OTHER: &str = "SN0002";
    let mock = mock::Broker::start(mock::HOST, answering());
    let shut = || {
        mock.closed
            .lock()
            .unwrap()
            .extend([SERIAL.into(), OTHER.into()])
    };
    shut();
    let mut one = printer(&mock, mock.trust.clone(), times(), SERIAL);
    // Not asked for: cut off, and it is said at what.
    let Err(Failure::Error(said)) = ask(&one, "printer.info") else {
        panic!("open");
    };
    assert!(said.contains("was to be listened to"), "{said}");
    // Once more at once, and then not before a while.
    assert_eq!(mock.connections.load(Ordering::Relaxed), 2);

    let asked = Arc::new(Mutex::new(Vec::new()));
    let opening = |serial: &'static str| -> Allow {
        let (closed, asked) = (mock.closed.clone(), asked.clone());
        Arc::new(move |pass| {
            assert_eq!(pass.client_id, "app-42");
            lock(&closed).remove(serial);
            lock(&asked).push(serial);
            Ok(())
        })
    };
    one.broker = Arc::new(Broker::with(mock.trust.clone(), times()));
    one.allow = opening(SERIAL);
    let other = Printer {
        broker: one.broker.clone(),
        source: one.source.clone(),
        allow: opening(OTHER),
        serial: OTHER.into(),
    };
    for printer in [&one, &other, &one] {
        assert!(ask(printer, "printer.info").is_ok());
    }
    assert_eq!(*lock(&asked), [SERIAL, OTHER]);
    assert_eq!(mock.connections.load(Ordering::Relaxed), 3);
    shut();
    mock.cut();
    let until = Instant::now() + Duration::from_secs(10);
    while lock(&asked).len() < 3 || ask(&one, "printer.info").is_err() {
        assert!(Instant::now() < until, "not opened again");
        let _ = ask(&one, "printer.info");
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(*lock(&asked), [SERIAL, OTHER, SERIAL]);
}

#[test]
fn a_printer_refused_leaves_the_others_and_an_old_certificate_is_replaced() {
    let mock = mock::Broker::start(mock::HOST, answering());
    let slow = Times {
        again: Duration::from_secs(20),
        ..times()
    };
    let one = printer(&mock, mock.trust.clone(), slow, SERIAL);
    let count = Arc::new(AtomicU64::new(0));
    let asked = count.clone();
    let refused = Printer {
        broker: one.broker.clone(),
        source: one.source.clone(),
        allow: Arc::new(move |_| {
            asked.fetch_add(1, Ordering::Relaxed);
            Err(Trouble::Said("not yours".into()))
        }),
        serial: "SN0009".into(),
    };
    for _ in 0..3 {
        let failed = ask(&refused, "printer.info");
        assert_eq!(failed, Err(Failure::Error("not yours".into())));
        assert!(ask(&one, "printer.info").is_ok());
    }
    assert_eq!(count.load(Ordering::Relaxed), 1);
    assert_eq!(mock.connections.load(Ordering::Relaxed), 1);

    // The certificate kept is over: another is asked for, once.
    let (passes, tries) = (Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)));
    let (new, tried, source) = (passes.clone(), tries.clone(), one.source.clone());
    let late = Printer {
        broker: one.broker.clone(),
        source: Arc::new(move || {
            new.fetch_add(1, Ordering::Relaxed);
            source()
        }),
        allow: Arc::new(move |_| match tried.fetch_add(1, Ordering::Relaxed) {
            0 => Err(Trouble::Certificate),
            _ => Ok(()),
        }),
        serial: "SN0002".into(),
    };
    assert!(ask(&late, "printer.info").is_ok());
    assert_eq!(passes.load(Ordering::Relaxed), 1);
    assert_eq!(tries.load(Ordering::Relaxed), 2);
    assert_eq!(mock.connections.load(Ordering::Relaxed), 2);
}

/// The first tries fail as they do in the field: the broker cuts the line
/// off, or takes the question and never passes it on. The printer is there
/// without anybody picking another one in between.
#[test]
fn a_printer_is_reached_though_the_first_tries_fail() {
    // Cut off once: one question is enough.
    let mock = mock::Broker::start(mock::HOST, answering());
    let tries = Arc::new(AtomicU64::new(0));
    let closing = |mock: &mock::Broker, tries: &Arc<AtomicU64>, opened_at: u64| -> Allow {
        let (closed, tries) = (mock.closed.clone(), tries.clone());
        Arc::new(move |_| {
            if tries.fetch_add(1, Ordering::Relaxed) + 1 >= opened_at {
                lock(&closed).remove(SERIAL);
            }
            Ok(())
        })
    };
    lock(&mock.closed).insert(SERIAL.into());
    let mut late = printer(&mock, mock.trust.clone(), times(), SERIAL);
    late.allow = closing(&mock, &tries, 2);
    assert!(ask(&late, "printer.info").is_ok());
    assert_eq!(tries.load(Ordering::Relaxed), 2);
    assert_eq!(mock.methods(), ["printer.info"]);

    // Silent: the way is opened anew each time, on another connection.
    let deaf = Arc::new(AtomicU64::new(2));
    let left = deaf.clone();
    let mock = mock::Broker::start(
        mock::HOST,
        Arc::new(move |_, _| {
            let deaf = left.load(Ordering::Relaxed);
            left.store(deaf.saturating_sub(1), Ordering::Relaxed);
            (deaf == 0).then(|| json!({ "result": 1 }))
        }),
    );
    let short = Times {
        first: Duration::from_millis(300),
        ..times()
    };
    let tries = Arc::new(AtomicU64::new(0));
    let mut silent = printer(&mock, mock.trust.clone(), short, SERIAL);
    silent.allow = closing(&mock, &tries, 1);
    let list = "printer.objects.list";
    let began = Instant::now();
    assert!(ask(&silent, list).is_err());
    assert!(ask(&silent, list).is_err());
    assert_eq!(ask(&silent, list), Ok(json!(1)));
    // The first two give up after their short time, not after `ask`'s 8 s
    // each. Three connections alone can take a busy Windows machine 6 s.
    assert!(began.elapsed() < Duration::from_secs(15));
    assert_eq!(tries.load(Ordering::Relaxed), 3);
    assert_eq!(mock.connections.load(Ordering::Relaxed), 3);
}

/// One that is off is asked less often after a while, unless the person
/// wants it now; and it leaves the others their connection.
#[test]
fn a_printer_that_is_off_is_let_be_until_somebody_wants_it() {
    let mock = mock::Broker::start(
        mock::HOST,
        Arc::new(|serial, _| (serial != "SN0002").then(|| json!({ "result": 1 }))),
    );
    let slow = Times {
        first: Duration::from_millis(100),
        again: Duration::from_secs(20),
        ..times()
    };
    let on = printer(&mock, mock.trust.clone(), slow, SERIAL);
    let off = Printer {
        broker: on.broker.clone(),
        source: on.source.clone(),
        allow: on.allow.clone(),
        serial: "SN0002".into(),
    };
    let list = "printer.objects.list";
    assert!(ask(&on, list).is_ok());
    for _ in 0..8 {
        let Err(Failure::Error(said)) = ask(&off, list) else {
            panic!("answered");
        };
        assert!(said.contains("did not answer"), "{said}");
    }
    assert_eq!(mock.methods().len(), 5);
    on.broker.afresh("SN0002");
    assert!(ask(&off, list).is_err());
    assert_eq!(mock.methods().len(), 6);
    assert!(ask(&on, list).is_ok());
    assert_eq!(mock.connections.load(Ordering::Relaxed), 1);
}
