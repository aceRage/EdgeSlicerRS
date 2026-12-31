//! When a phone is told how far a print is, after the reference's own
//! cases (live_activity_push_tests.cpp).

use super::*;

/// A moment in 2026, in milliseconds.
const T0: i64 = 1_790_000_000_000;
const S: i64 = 1000;

fn row(state: &str, percent: i64, left: i64) -> Value {
    json!({
        "id": "p1", "name": "Left", "model": "M", "kind": "printhost", "vendor": "printhost",
        "state": state, "status": state, "print_status": state, "online": true,
        "printing": state == "printing", "percent": percent, "left_time_s": left,
        "job": "benchy.gcode", "task": "benchy.gcode", "layer": 10, "total_layers": 100,
        "stale": false, "age_s": 0, "ip": "192.0.2.7",
    })
}

/// An activity the app has registered.
fn registered() -> Track {
    let mut track = Track::default();
    track.register(
        "ab".repeat(40),
        job_key(&row("printing", 0, 0)),
        Some(T0),
        T0,
    );
    track
}

/// Asks, and says it was told.
fn told(track: &mut Track, row: &Value, now: i64) -> Option<(Do, bool)> {
    let step = track.next(Some(row), false, true, now)?;
    track.done(&step, Some(row), false, now);
    Some((step.what, step.urgent))
}

const ROUTINE: Option<(Do, bool)> = Some((Do::Update, false));
const URGENT: Option<(Do, bool)> = Some((Do::Update, true));

#[test]
fn the_content_is_what_the_app_reads_and_names_nothing() {
    let mut printing = row("printing", 25, 3000);
    printing["age_s"] = json!(5);
    let content = Content::of(&printing, T0);
    let read = T0 / 1000 - 5 - APPLE;
    assert_eq!(
        content.told(),
        json!({
            "state": "printing", "stale": false, "percent": 25, "layer": 10, "totalLayers": 100,
            "asOf": read, "eta": read + 3000, "barStart": read - 1000,
        })
    );
    // A pause has no end; a finished print is whole, whatever was read.
    let paused = Content::of(&row("paused", 25, 3000), T0).told();
    assert!(paused.get("eta").is_none() && paused.get("barStart").is_none());
    let done = Content::of(&row("complete", 99, 0), T0).told();
    assert_eq!(
        (&done["state"], &done["percent"]),
        (&json!("finished"), &json!(100))
    );
    let mut away = printing.clone();
    away["online"] = json!(false);
    assert_eq!(Content::of(&away, T0).told()["stale"], true);

    let start = content.start("opaque", T0);
    assert_eq!(start["attributes-type"], "PrintActivityAttributes");
    assert_eq!(
        start["attributes"],
        json!({ "printerId": "opaque", "printerName": "", "jobKey": "" })
    );
    assert_eq!(start["stale-date"], T0 / 1000 + 300);
    assert_eq!(start["relevance-score"], 32.5);
    for all in [start, content.update(T0), content.end(T0, 7)] {
        let all = all.to_string();
        for hidden in ["p1", "Left", "benchy", "192.0.2.7"] {
            assert!(!all.contains(hidden), "{hidden}");
        }
    }
}

#[test]
fn the_job_key_is_the_apps() {
    assert_eq!(
        job_key(&json!({ "job": "benchy.gcode" })),
        "a9e667fc64ee062e"
    );
    assert_eq!(
        job_key(&json!({ "job": " benchy.gcode " })),
        "a9e667fc64ee062e"
    );
    assert_eq!(job_key(&json!({ "job": "" })), "");
}

#[test]
fn progress_is_told_at_most_every_half_minute() {
    let mut track = registered();
    let mut ask =
        |percent, left, at| told(&mut track, &row("printing", percent, left), T0 + at * S);
    assert_eq!(ask(10, 3000, 0), ROUTINE);
    assert_eq!(ask(11, 2990, 10), None);
    assert_eq!(ask(11, 2970, 30), ROUTINE);
    // The end moves by a minute; then nothing is new for three.
    assert_eq!(ask(11, 3000, 60), ROUTINE);
    assert_eq!(ask(11, 2830, 230), None);
    assert_eq!(ask(11, 2820, 240), ROUTINE);
}

#[test]
fn a_pause_is_urgent_and_said_twice_and_going_on_is_not() {
    let mut track = registered();
    let (on, off) = (row("printing", 40, 3000), row("paused", 40, 3000));
    assert_eq!(told(&mut track, &on, T0), ROUTINE);
    assert_eq!(told(&mut track, &off, T0 + 10 * S), URGENT);
    assert_eq!(told(&mut track, &off, T0 + 13 * S), None);
    assert_eq!(
        told(&mut track, &off, T0 + 20 * S),
        Some((Do::Repeat, false))
    );
    assert_eq!(told(&mut track, &off, T0 + 30 * S), None);
    assert_eq!(told(&mut track, &on, T0 + 51 * S), ROUTINE);
    assert_eq!(told(&mut track, &off, T0 + 54 * S), URGENT);
    assert_eq!(told(&mut track, &on, T0 + 55 * S), ROUTINE);
    // Two urgent ones are ten seconds apart; the later is not lost.
    assert_eq!(told(&mut track, &off, T0 + 58 * S), None);
    assert_eq!(told(&mut track, &off, T0 + 64 * S), URGENT);
}

#[test]
fn an_end_stays_ten_minutes_and_a_cancelled_one_goes() {
    for (state, stays) in [
        ("complete", 600),
        ("error", 600),
        ("cancelled", 0),
        ("standby", 0),
    ] {
        let mut track = registered();
        told(&mut track, &row("printing", 90, 300), T0);
        let end = row(state, 90, 0);
        let step = track.next(Some(&end), false, true, T0 + 5 * S).unwrap();
        assert_eq!((step.what, step.urgent), (Do::End, true), "{state}");
        assert_eq!(step.gone, T0 / 1000 + 5 + stays, "{state}");
        // An end nobody saw shows what was last known.
        let shown = if state == "standby" {
            "printing"
        } else {
            Phase::of(state).word()
        };
        assert_eq!(step.content.phase.word(), shown);
        track.done(&step, Some(&end), false, T0 + 5 * S);
        assert!(track.next(Some(&end), false, true, T0 + 9 * S).is_none());
        assert!(track.is_empty(), "{state}");
    }
    // A printer that is not set up any more.
    let step = registered().next(None, false, true, T0).unwrap();
    assert_eq!((step.what, step.gone), (Do::End, T0 / 1000));
}

#[test]
fn a_print_the_phone_has_nothing_of_is_started_once() {
    let on = row("printing", 5, 3000);
    let mut track = Track::default();
    assert_eq!(told(&mut track, &on, T0), None);
    assert_eq!(told(&mut track, &on, T0 + 29 * S), None);
    let start = Some((Do::Start, true));
    let mut unable = track.clone();
    assert!(unable.next(Some(&on), false, false, T0 + 30 * S).is_none());
    assert_eq!(told(&mut track, &on, T0 + 30 * S), start);
    assert_eq!(told(&mut track, &on, T0 + 3000 * S), None);
    // The app names no job: it is the one it was started for.
    track.register("cd".repeat(40), String::new(), None, T0 + 31 * S);
    assert_eq!(track.job, job_key(&on));
    assert_eq!(told(&mut track, &on, T0 + 40 * S), ROUTINE);
    // Its person takes it away: not again for this print, but for the next
    // one, also of the same file.
    track.end(true);
    assert_eq!(told(&mut track, &on, T0 + 100 * S), None);
    assert_eq!(told(&mut track, &row("standby", 0, 0), T0 + 200 * S), None);
    assert_eq!(told(&mut track, &on, T0 + 210 * S), None);
    assert_eq!(told(&mut track, &on, T0 + 240 * S), start);
}

#[test]
fn another_takes_over_before_apple_ends_it() {
    let mut track = registered();
    let on = row("printing", 40, 9000);
    told(&mut track, &on, T0);
    let late = T0 + RESTART_MS;
    assert!(track.next(Some(&on), false, false, late).unwrap().what == Do::Update);
    assert_eq!(told(&mut track, &on, late), Some((Do::Restart, true)));
    assert_eq!(told(&mut track, &on, late + 60 * S), None);

    // So does the next print; without leave to start one, the old one ends.
    let mut track = registered();
    told(&mut track, &on, T0);
    let mut next = row("printing", 1, 9000);
    next["job"] = json!("other.gcode");
    let mut unable = track.clone();
    assert_eq!(
        unable.next(Some(&next), false, false, T0 + S).unwrap().what,
        Do::End
    );
    assert_eq!(told(&mut track, &next, T0 + S), Some((Do::Restart, true)));
}

#[test]
fn android_is_told_from_the_first_state_worth_it() {
    let mut track = Track::default();
    let mut ask = |row: &Value, at: i64| {
        let step = track.next(Some(row), true, false, T0 + at * S)?;
        track.done(&step, Some(row), true, T0 + at * S);
        Some((step.what, step.urgent))
    };
    assert_eq!(ask(&row("standby", 0, 0), 0), None);
    assert_eq!(ask(&row("printing", 0, 3000), 10), ROUTINE);
    assert_eq!(ask(&row("paused", 1, 0), 20), URGENT);
    // Google drops none, so there is no second.
    assert_eq!(ask(&row("paused", 1, 0), 40), None);
    assert_eq!(ask(&row("complete", 100, 0), 50), Some((Do::End, true)));
    assert_eq!(ask(&row("complete", 100, 0), 60), None);
    // It reads a small row, without the address.
    let read: Value = serde_json::from_str(&sealed_text(&row("paused", 1, 0), T0)).unwrap();
    assert_eq!(
        (&read["kind"], &read["printer_id"]),
        (&json!("progress"), &json!("p1"))
    );
    assert_eq!(
        (&read["row"]["state"], &read["row"]["job"]),
        (&json!("paused"), &json!("benchy.gcode"))
    );
    assert!(read["row"].get("ip").is_none());
}

#[test]
fn nothing_is_said_of_a_printer_that_never_answered_nor_too_soon_again() {
    let mut track = registered();
    let mut silent = row("unknown", 0, 0);
    silent["online"] = json!(false);
    assert!(track.next(Some(&silent), false, true, T0).is_none());
    track.held = T0 + 30 * S;
    let on = row("printing", 40, 9000);
    assert!(track.next(Some(&on), false, true, T0 + 29 * S).is_none());
    assert!(track.next(Some(&on), false, true, T0 + 30 * S).is_some());
}

#[test]
fn a_long_print_costs_about_one_a_percent() {
    let mut track = registered();
    let whole = 4 * 3600;
    let count = (0..whole).step_by(10).filter(|at| {
        let on = row("printing", at * 100 / whole, whole - at);
        told(&mut track, &on, T0 + at * S).is_some()
    });
    let count = count.count();
    assert!((95..=110).contains(&count), "{count}");
}

#[test]
fn what_is_kept_is_read_again() {
    let mut track = registered();
    track.dismissed = "x".into();
    let kept = track.kept("p1").unwrap();
    assert_eq!(Track::read(&kept), Some(("p1".to_owned(), track)));
    assert_eq!(Track::default().kept("p1"), None);
}

/// A printer that is switched off, or a network that is down.
#[test]
fn a_printer_out_of_reach_is_told_of_once_and_ends_after_an_hour() {
    let gone = |left: i64| {
        let mut row = row("printing", 40, 3000);
        (row["online"], row["age_s"]) = (json!(false), json!(left));
        row
    };
    let mut track = registered();
    assert_eq!(told(&mut track, &row("printing", 40, 3000), T0), ROUTINE);
    assert_eq!(told(&mut track, &gone(60), T0 + 60 * S), ROUTINE);
    for at in [120, 600, 3599] {
        assert_eq!(told(&mut track, &gone(at), T0 + at * S), None, "{at}");
    }
    // Nor is it started again, whatever Apple's eight hours say.
    let mut old = track.clone();
    old.started = T0 - RESTART_MS;
    assert_eq!(told(&mut old, &gone(700), T0 + 700 * S), None);
    let end = track.next(Some(&gone(3600)), false, true, T0 + 3600 * S);
    let end = end.unwrap();
    assert_eq!((end.what, end.gone), (Do::End, T0 / 1000 + 3600));
    track.done(&end, Some(&gone(3600)), false, T0 + 3600 * S);
    assert_eq!(told(&mut track, &gone(4000), T0 + 4000 * S), None);
    // It answers again, and still prints.
    let back = told(&mut track, &row("printing", 90, 300), T0 + 5000 * S);
    assert_eq!(back, Some((Do::Start, true)));

    // Android: once it has ended there, it stays so until then.
    let mut track = Track::default();
    let mut ask = |row: &Value, at: i64| {
        let step = track.next(Some(row), true, false, T0 + at * S)?;
        track.done(&step, Some(row), true, T0 + at * S);
        Some(step.what)
    };
    assert_eq!(ask(&gone(10), 10), None);
    assert_eq!(ask(&row("printing", 40, 3000), 20), Some(Do::Update));
    assert_eq!(ask(&gone(60), 80), Some(Do::Update));
    assert_eq!(ask(&gone(3600), 3620), Some(Do::End));
    assert_eq!(ask(&gone(3700), 3720), None);
}

#[test]
fn a_start_nobody_answered_is_not_sent_again_at_once() {
    let on = row("printing", 5, 3000);
    let mut track = Track::default();
    track.under_way_since(T0 - GRACE_MS);
    assert_eq!(
        track.next(Some(&on), false, true, T0).unwrap().what,
        Do::Start
    );
    track.unclear(Some(&on), T0);
    // Also not by a hub that was started again meanwhile.
    let (_, mut again) = Track::read(&track.kept("p1").unwrap()).unwrap();
    again.under_way_since(T0 - GRACE_MS);
    for track in [&mut track, &mut again] {
        let before = track.next(Some(&on), false, true, T0 + UNCLEAR_MS - 1);
        assert_eq!(before, None);
        let after = track.next(Some(&on), false, true, T0 + UNCLEAR_MS);
        assert_eq!(after.unwrap().what, Do::Start);
    }
    // The phone had it after all.
    track.register("cd".repeat(40), String::new(), None, T0 + 60 * S);
    assert_eq!(track.job, job_key(&on));
    assert_eq!(told(&mut track, &on, T0 + 70 * S), ROUTINE);
}

#[test]
fn what_the_app_says_again_changes_nothing() {
    let mut track = registered();
    let before = track.kept("p1");
    track.register("ab".repeat(40), track.job.clone(), None, T0 + 60 * S);
    assert_eq!(track.kept("p1"), before);
    track.register("cd".repeat(40), String::new(), None, T0 + 60 * S);
    assert_eq!(track.started, T0 + 60 * S);
}
