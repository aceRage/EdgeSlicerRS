//! The service's answers as the C++ application's hosted_push_tests.cpp has
//! them, and the schedule by a clock of the test's own.

use std::sync::{
    Arc,
    atomic::{AtomicI64, Ordering},
};

use ring::signature::{ED25519, UnparsedPublicKey};

use super::*;

/// RFC 8032's second example.
const SEED: &str = "4ccd089b28ff96da9db6c346ec114e0f5b8a319f35aba624da8cf6ed4fb8a6fb";
const PUBLIC: &str = "3d4017c3e843895a92b70aa74d1b7ebc9c982ccf2ec4968cc0cd55f12af4660c";

pub(crate) fn unhex(text: &str) -> Vec<u8> {
    (0..text.len() / 2)
        .map(|i| u8::from_str_radix(&text[2 * i..2 * i + 2], 16).unwrap())
        .collect()
}

fn identity() -> Identity {
    Identity {
        hubid: "0123456789abcdef".into(),
        public_key: PUBLIC.into(),
        pair: Ed25519KeyPair::from_seed_and_public_key(&unhex(SEED), &unhex(PUBLIC)).unwrap(),
    }
}

fn message(platform: &str) -> Message {
    Message {
        platform: platform.into(),
        token: "a-token-of-a-phone".into(),
        env: "production".into(),
        bundle: "org.example.app".into(),
        sealed: "c2VhbGVk-text".into(),
        collapse: "AbCdEfGhIjKlMnOpQrStUvWx".into(),
        thread: "tAbCdEfGhIjKlMnOp".into(),
        urgent: true,
        ttl: 1800,
        level: "time-sensitive",
        wake: true,
        live: Live::No,
    }
}

fn reply(status: u16, body: &str) -> Reply {
    Reply {
        status,
        body: body.into(),
        retry_after: None,
    }
}

const TAKEN: &str = r#"{"ok":true,"status":200,"source":"apns","host":"api.push.apple.com"}"#;

fn own(status: u16, code: &str) -> Reply {
    let body = json!({ "ok": false, "status": status, "error": code, "source": "forwarder" });
    reply(status, &body.to_string())
}

struct Call {
    url: String,
    headers: Vec<(String, String)>,
    body: String,
}

/// A service that gives one answer after another, and what it was asked.
fn scripted(answers: Vec<Reply>) -> (Service, Arc<Mutex<Vec<Call>>>) {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let (seen, answers) = (calls.clone(), Mutex::new(VecDeque::from(answers)));
    let post: Post = Box::new(move |url, headers, body| {
        let own = |(name, value): &(&str, &str)| ((*name).to_owned(), (*value).to_owned());
        seen.lock().unwrap().push(Call {
            url: url.into(),
            headers: headers.iter().map(own).collect(),
            body: body.into(),
        });
        answers.lock().unwrap().pop_front().unwrap_or_default()
    });
    let service = Service::through("https://push.example.test/", identity(), post).unwrap();
    (service, calls)
}

#[test]
fn a_request_is_signed_whole_and_says_no_more_than_it_must() {
    let signed = identity().pair;
    // RFC 8032, 7.1, test 2.
    assert_eq!(
        hex(signed.sign(&[0x72]).as_ref()),
        "92a009a9f0d4cab8720e820b5f642540a2b27b5416503f8fb3762223ebdb69da\
         085ac1e43e15996e458f3613d0f11d8c387b2eaeb4302aeeb00d291612bb0c00"
    );
    let (service, calls) = scripted(vec![reply(200, TAKEN)]);
    let answer = service.send(&message("apns"), || 1_789_000_000_123);
    assert!(answer.ok && answer.host == "api.push.apple.com");
    let calls = calls.lock().unwrap();
    let call = &calls[0];
    assert_eq!(call.url, "https://push.example.test/v1/send");
    let names: Vec<&str> = call.headers.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(
        names,
        ["Content-Type", "X-Hub-Id", "X-Hub-Sig", "X-Hub-Key"]
    );
    let signature = crate::known::unb64url(&call.headers[2].1).unwrap();
    UnparsedPublicKey::new(&ED25519, unhex(PUBLIC))
        .verify(call.body.as_bytes(), &signature)
        .unwrap();
    let mut body: Value = serde_json::from_str(&call.body).unwrap();
    let nonce = body["nonce"].take();
    assert_eq!(nonce.as_str().unwrap().len(), 32);
    assert_eq!(
        body,
        json!({
            "v": 1, "op": "send", "ts": 1_789_000_000, "nonce": null, "platform": "apns",
            "env": "production", "token": "a-token-of-a-phone", "bundle": "org.example.app",
            "e": "c2VhbGVk-text", "collapse": "AbCdEfGhIjKlMnOpQrStUvWx",
            "thread": "tAbCdEfGhIjKlMnOp", "priority": 10, "ttl": 1800,
            "level": "time-sensitive", "wake": true,
        })
    );
    let google: Value = serde_json::from_str(&body_of(&message("fcm"), 1, "n")).unwrap();
    for apples in ["env", "level", "wake"] {
        assert!(google.get(apples).is_none(), "{apples}");
    }
}

/// The table of hosted_push_tests.cpp, "the answer maps onto PushResult".
#[test]
fn each_answer_has_its_consequence() {
    let from = |source: &str, status: u16, code: &str, gone: bool| {
        let body =
            json!({ "ok": false, "status": status, "error": code, "source": source, "gone": gone });
        reply(status, &body.to_string())
    };
    let rows = [
        (reply(200, TAKEN), Next::Done),
        (from("apns", 410, "Unregistered", true), Next::Gone),
        (from("fcm", 404, "UNREGISTERED", true), Next::Gone),
        (from("apns", 400, "BadDeviceToken", true), Next::Drop),
        (
            from("apns", 400, "DeviceTokenNotForTopic", true),
            Next::Drop,
        ),
        (from("fcm", 403, "SENDER_ID_MISMATCH", false), Next::Drop),
        (from("apns", 429, "TooManyRequests", false), Next::Later),
        (from("apns", 503, "upstream_auth", false), Next::Later),
        (own(401, "unknown_hub"), Next::WithKey),
        (own(401, "stale_timestamp"), Next::WithClock),
        (own(401, "bad_signature"), Next::Fault),
        (own(401, "bad_hub_id"), Next::Fault),
        (own(403, "suspended"), Next::Suspended),
        (own(400, "invalid_request"), Next::Drop),
        (own(404, "not_found"), Next::Drop),
        (own(405, "method_not_allowed"), Next::Fault),
        (own(409, "replay"), Next::WithNonce),
        (own(413, "body_too_large"), Next::Drop),
        (own(429, "rate_limited"), Next::Later),
        (own(429, "daily_quota"), Next::Quota),
        (own(429, "device_limit"), Next::Quota),
        (own(503, "credentials_not_installed"), Next::Quota),
        (own(502, "upstream_unreachable"), Next::Later),
        (own(500, "internal"), Next::Later),
        (from("forwarder", 400, "invalid_request", true), Next::Drop),
        (reply(502, ""), Next::Later),
        (reply(503, "<html>unavailable</html>"), Next::Later),
        (reply(0, ""), Next::Later),
        (reply(200, r#"{"status":"x","error":7}"#), Next::Drop),
    ];
    for (reply, next) in rows {
        let answer = Answer::read(&reply, "push.example.test");
        assert_eq!(answer.next(), next, "{reply:?}");
        assert_eq!(answer.ok, answer.error.is_empty(), "{reply:?}");
    }
}

#[test]
fn what_can_be_put_right_is_tried_once_more_at_once() {
    let sent = |calls: &Mutex<Vec<Call>>| -> Vec<Value> {
        (calls.lock().unwrap().iter())
            .map(|call| serde_json::from_str(&call.body).unwrap())
            .collect()
    };
    // A service that does not take the key along: told of it, then again.
    let (service, calls) = scripted(vec![
        own(401, "unknown_hub"),
        reply(200, r#"{"ok":true,"status":200}"#),
        reply(200, TAKEN),
    ]);
    assert!(service.send(&message("fcm"), || 5000).ok);
    let bodies = sent(&calls);
    assert_eq!(
        (&bodies[1]["op"], &bodies[1]["pubkey"]),
        (&json!("register"), &json!(PUBLIC))
    );
    assert_ne!(bodies[0]["nonce"], bodies[2]["nonce"]);

    // A clock an hour behind: the next ones are right from the start.
    let mut stale = own(401, "stale_timestamp");
    stale.body = stale.body.replace('{', r#"{"server_time":3605,"#);
    let (service, calls) = scripted(vec![stale, reply(200, TAKEN), reply(200, TAKEN)]);
    assert!(service.send(&message("fcm"), || 5000).ok);
    assert!(service.send(&message("fcm"), || 6000).ok);
    let times: Vec<Value> = sent(&calls).iter().map(|b| b["ts"].clone()).collect();
    assert_eq!(times, [5, 3605, 3606]);

    // Never without an end.
    let (service, calls) = scripted(vec![own(409, "replay"), own(409, "replay"), own(500, "x")]);
    assert_eq!(service.send(&message("fcm"), || 0).status, 409);
    assert_eq!(calls.lock().unwrap().len(), 2);
}

#[test]
fn a_hub_that_may_not_send_does_not_ask_again_and_again() {
    let mut spent = own(429, "daily_quota");
    spent.body = spent.body.replace('{', r#"{"retry_after":3600,"#);
    let (service, calls) = scripted(vec![spent, reply(200, TAKEN)]);
    let clock = AtomicI64::new(0);
    let now = || clock.load(Ordering::Relaxed);
    assert_eq!(service.send(&message("fcm"), now).next(), Next::Quota);
    assert_eq!(service.send(&message("fcm"), now).next(), Next::Quota);
    assert_eq!(calls.lock().unwrap().len(), 1);
    assert!(service.trouble().contains("daily_quota"));
    clock.store(3_600_001, Ordering::Relaxed);
    assert!(service.send(&message("fcm"), now).ok);
    assert_eq!(service.trouble(), "");

    let mut out = own(403, "suspended");
    out.body = out.body.replace('{', r#"{"message":"too much","#);
    let (service, calls) = scripted(vec![out, reply(200, TAKEN)]);
    assert_eq!(service.send(&message("fcm"), now).next(), Next::Suspended);
    assert_eq!(service.send(&message("fcm"), now).next(), Next::Drop);
    assert_eq!(calls.lock().unwrap().len(), 1);
    let at = now();
    assert!(service.closed(at).unwrap().ends_with(": too much"));
    // A day later it is asked again, and is told of until it takes one.
    assert_eq!(service.closed(at + SUSPENDED_MS), None);
    assert!(service.trouble().ends_with(": too much"));
    clock.store(at + SUSPENDED_MS, Ordering::Relaxed);
    assert!(service.send(&message("fcm"), now).ok);
    assert_eq!(
        (service.closed(at), service.trouble()),
        (None, String::new())
    );
}

#[test]
fn no_error_tells_a_token_or_what_was_sealed() {
    let body = json!({
        "ok": false, "status": 400, "source": "fcm", "error": "INVALID",
        "message": "a-token-of-a-phone\nis not one; c2VhbGVk-text in tAbCdEfGhIjKlMnOp",
    });
    let (service, _) = scripted(vec![reply(400, &body.to_string())]);
    let answer = service.send(&message("fcm"), || 0);
    // The line's end is written as \n in JSON, and comes out as a space.
    assert_eq!(answer.error, "INVALID: *** is not one; *** in ***");
}

#[test]
fn an_address_is_taken_with_tls_or_on_this_computer() {
    for good in [
        ADDRESS,
        "https://push.example.test:8443/",
        "http://127.0.0.1:9",
    ] {
        assert!(Service::new(good, identity()).is_ok(), "{good}");
    }
    for bad in [
        "",
        "https://",
        "https://a b",
        "ftp://x",
        "http://push.example.test",
        "http://127.0.0.1.example.test",
        "http://127.0.0.1@example.test",
    ] {
        assert!(Service::new(bad, identity()).is_err(), "{bad}");
    }
}

#[test]
fn the_steps_between_tries_are_the_references() {
    let steps: Vec<i64> = (0..5).map(|tries| wait_ms(tries, 0.0)).collect();
    assert_eq!(steps, [5_000, 30_000, 120_000, 300_000, 300_000]);
    assert_eq!((wait_ms(0, -1.0), wait_ms(0, 7.0)), (4_000, 6_000));
}

#[test]
fn what_waits_is_tried_until_it_is_no_news_any_more() {
    let down = Answer::default();
    let mut waiting = Waiting::after("d", message("fcm"), 0, 0, &down);
    let (mut tries, mut now) = (0, 0);
    while let Some(one) = waiting {
        assert!(one.next > now && one.next < GIVE_UP_MS);
        now = one.next;
        tries += 1;
        waiting = one.again(now, &down);
    }
    // 5 s, 30 s, 2 min, then every 5 minutes to the end of the half hour.
    assert!((7..=10).contains(&tries), "{tries}");

    let brief = Message {
        ttl: 300,
        ..message("fcm")
    };
    let asked = |seconds| Answer {
        retry_after: Some(seconds),
        ..Answer::default()
    };
    assert!(Waiting::after("d", brief.clone(), 0, 0, &asked(400)).is_none());
    let one = Waiting::after("d", brief, 0, 0, &asked(200)).unwrap();
    assert_eq!(one.next, 200_000);

    let mut queue = Queue::default();
    let make = |device: usize| {
        Waiting::after(&device.to_string(), message("fcm"), 0, 0, &asked(60)).unwrap()
    };
    for device in 0..WAITING {
        assert!(queue.push(make(device)).is_none());
    }
    assert_eq!(queue.push(make(99)).unwrap().device, "0");
    assert_eq!((queue.len(), queue.next()), (WAITING, Some(60_000)));
    assert!(queue.due(59_999).is_none());
    let (first, late) = queue.due(60_000).unwrap();
    assert_eq!((first.device.as_str(), late), ("1", false));
    queue.forget("2");
    let (next, late) = queue.due(GIVE_UP_MS).unwrap();
    assert_eq!((next.device.as_str(), late), ("3", true));
    queue.clear();
    assert_eq!(queue.next(), None);
}

#[test]
fn the_wait_a_service_asks_for_is_a_day_at_most() {
    let of = |text| seconds(text);
    assert_eq!((of(" 30 "), of("-5"), of("x")), (Some(30), Some(0), None));
    assert_eq!(of("9223372036854775807"), Some(86400));
}
