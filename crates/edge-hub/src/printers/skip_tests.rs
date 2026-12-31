//! Skipping objects, against the device library's mock U1 on 127.0.0.1, and
//! the rules by themselves (the reference's skip_objects_tests.cpp).

use std::sync::Arc;

use edge_devices::hosts::mock;

use super::super::tests::{Mocks, listed};
use super::*;

const PHONE: IpAddr = IpAddr::V4(std::net::Ipv4Addr::new(192, 0, 2, 7));
const OTHER: IpAddr = IpAddr::V4(std::net::Ipv4Addr::new(192, 0, 2, 8));

/// A printer with three objects on it, and a hub's board that knows it.
fn printing() -> (Board, mock::Printer, Arc<std::sync::Mutex<mock::U1State>>) {
    let (printer, state) = mock::u1(mock::U1Setup {
        state: "printing",
        // Enough looks at it that it does not end meanwhile.
        steps: 1_000_000,
        ..mock::U1Setup::default()
    });
    {
        let mut state = state.lock().unwrap();
        state.files.push(("plate.gcode".into(), 1000));
        state.printing = Some("plate.gcode".into());
        state.ran = Some(600.0);
        state.parts = Some(json!({
            "objects": [
                { "name": "CUBE_ID_0_COPY_0", "center": [100.0, 100.0], "polygon": [[90.0, 90.0], [110.0, 90.0], [110.0, 110.0], [90.0, 110.0]] },
                { "name": "CUBE_ID_0_COPY_1", "center": [140.0, 100.0], "polygon": [] },
                { "name": "BENCHY_3DBENCHY_ID_1_COPY_0", "center": null },
            ],
            "excluded_objects": [], "current_object": "CUBE_ID_0_COPY_0",
        }));
    }
    let list = Mocks(vec![listed("u1", "Left", "Snapmaker U1", &printer)]);
    let board = Board::start(Arc::new(list), |_| {}).unwrap();
    board.look(Duration::from_secs(10));
    (board, printer, state)
}

fn form(ids: &str) -> Vec<(String, String)> {
    [("action", ACTION), ("ids", ids), ("confirm", "1")]
        .map(|(key, value)| (key.to_owned(), value.to_owned()))
        .to_vec()
}

fn follow(board: &Board, answer: &Value) -> Value {
    let number = answer["job"].as_u64().unwrap();
    for _ in 0..1000 {
        let job = board.job(number).unwrap();
        if job["state"] != "running" {
            return job;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("the command never ended");
}

fn code(answer: Result<Value, Cannot>) -> (u16, &'static str) {
    let why = answer.unwrap_err();
    (why.status, why.code)
}

#[test]
fn a_phone_lists_the_objects_and_skips_one() {
    let (board, _printer, state) = printing();
    let row = |board: &Board| board.rows("")[0]["skip_objects"].clone();
    assert_eq!(
        row(&board),
        json!({ "available": true, "total": 3, "skipped": 0 })
    );
    let list = board.objects("u1", PHONE).unwrap();
    assert_eq!(
        list["printer"],
        json!({ "id": "u1", "name": "Left", "kind": "snapmaker" })
    );
    assert_eq!(
        (&list["source"], &list["printing"], &list["can_skip"]),
        (&json!("moonraker"), &json!(true), &json!(true))
    );
    assert_eq!(
        list["objects"][0],
        json!({
            "id": "CUBE_ID_0_COPY_0", "name": "Cube", "center": [100.0, 100.0],
            "polygon": [[90.0, 90.0], [110.0, 90.0], [110.0, 110.0], [90.0, 110.0]],
            "skipped": false, "current": true,
        })
    );
    let names = |list: &Value| -> Vec<String> {
        let objects = list["objects"].as_array().unwrap();
        objects
            .iter()
            .map(|o| o["name"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(names(&list), ["Cube", "Cube (2)", "Benchy 3dbenchy"]);
    assert_eq!(list["objects"][2]["center"], Value::Null);

    // As the phone spells it; the printer is told its own spelling.
    let asked = board.skip("u1", PHONE, &form("cube_id_0_copy_1")).unwrap();
    assert_eq!(
        (&asked["action"], &asked["printer"]),
        (&json!(ACTION), &json!("u1"))
    );
    let job = follow(&board, &asked);
    assert_eq!(
        (&job["state"], &job["text"], &job["error"]),
        (&json!("done"), &json!("Skipped."), &json!(""))
    );
    assert_eq!(
        state.lock().unwrap().scripts,
        ["EXCLUDE_OBJECT NAME=CUBE_ID_0_COPY_1"]
    );
    let list = board.objects("u1", PHONE).unwrap();
    assert_eq!(list["objects"][1]["skipped"], true);
    for _ in 0..200 {
        if row(&board)["skipped"] == 1 {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(
        row(&board),
        json!({ "available": true, "total": 3, "skipped": 1 })
    );

    // It is gone for good, and the last ones stay.
    assert_eq!(
        code(board.skip("u1", PHONE, &form("CUBE_ID_0_COPY_1"))),
        (409, "already_skipped")
    );
    let rest = "CUBE_ID_0_COPY_0,BENCHY_3DBENCHY_ID_1_COPY_0";
    assert_eq!(
        code(board.skip("u1", PHONE, &form(rest))),
        (400, "would_skip_all")
    );
    assert_eq!(state.lock().unwrap().scripts.len(), 1);
}

#[test]
fn what_a_phone_asks_wrongly_is_not_sent() {
    let (board, _printer, state) = printing();
    board.objects("u1", PHONE).unwrap();
    for (ids, wanted) in [
        ("", (400, "bad_ids")),
        ("CUBE_ID_0_COPY_0,,X", (400, "bad_ids")),
        ("CUBE_ID_0_COPY_0\nM112", (400, "bad_ids")),
        ("A;B", (400, "bad_ids")),
        ("NOT_THERE", (409, "unknown_object")),
        (
            "CUBE_ID_0_COPY_0,CUBE_ID_0_COPY_1,BENCHY_3DBENCHY_ID_1_COPY_0",
            (400, "would_skip_all"),
        ),
    ] {
        assert_eq!(code(board.skip("u1", PHONE, &form(ids))), wanted, "{ids:?}");
    }
    let unsure: Vec<_> = form("CUBE_ID_0_COPY_0").into_iter().take(2).collect();
    assert_eq!(code(board.skip("u1", PHONE, &unsure)), (400, "confirm"));
    assert_eq!(
        code(board.skip("u2", PHONE, &form("CUBE_ID_0_COPY_0"))),
        (404, "no_printer")
    );
    assert_eq!(code(board.objects("u2", PHONE)), (404, "no_printer"));
    // A phone that was shown no list.
    assert_eq!(
        code(board.skip("u1", OTHER, &form("CUBE_ID_0_COPY_0"))),
        (409, "stale_list")
    );
    let mut dry = form("cube_id_0_copy_0");
    dry.push(("dry_run".into(), "1".into()));
    let would = board.skip("u1", PHONE, &dry).unwrap();
    assert_eq!(
        (&would["ids"], would.get("job")),
        (&json!(["CUBE_ID_0_COPY_0"]), None)
    );
    assert!(state.lock().unwrap().scripts.is_empty());
    // None of these left the printer taken.
    assert!(
        !lock(&board.0.state)
            .jobs
            .iter()
            .any(|job| job.state == "running")
    );
}

/// The question is still open on the phone, and the same file is printed
/// again: the names are the same.
#[test]
fn a_list_of_the_print_before_is_no_list_of_this_one() {
    let (board, _printer, state) = printing();
    board.objects("u1", PHONE).unwrap();
    state.lock().unwrap().ran = Some(30.0);
    // Another phone has looked at the new one.
    board.objects("u1", OTHER).unwrap();
    let why = board
        .skip("u1", PHONE, &form("CUBE_ID_0_COPY_0"))
        .unwrap_err();
    assert_eq!(
        (why.code, why.message.as_str()),
        ("stale_list", OTHER_PRINT)
    );
    assert!(state.lock().unwrap().scripts.is_empty());
    let asked = board.skip("u1", OTHER, &form("CUBE_ID_0_COPY_0")).unwrap();
    assert_eq!(follow(&board, &asked)["state"], "done");
}

#[test]
fn a_print_that_cannot_says_why() {
    let (board, _printer, state) = printing();
    let set = |change: &dyn Fn(&mut mock::U1State)| change(&mut state.lock().unwrap());
    let refresh = || {
        ask(&board.0, "u1");
        board.rows("")[0]["skip_objects"].clone()
    };
    set(&|u1| u1.parts.as_mut().unwrap()["objects"] = json!([]));
    assert_eq!(code(board.objects("u1", PHONE)), (409, "labels_off"));
    assert_eq!(refresh()["reason"], "labels_off");
    set(&|u1| u1.parts = None);
    assert_eq!(code(board.objects("u1", PHONE)), (501, "unsupported"));
    assert_eq!(
        code(board.skip("u1", PHONE, &form("A"))),
        (501, "unsupported")
    );
    let row = refresh();
    assert_eq!(
        (&row["available"], &row["reason"]),
        (&json!(false), &json!("unsupported"))
    );
    assert!(
        row["message"]
            .as_str()
            .unwrap()
            .contains("[exclude_object]")
    );
    set(&|u1| {
        u1.parts = Some(json!({ "objects": [], "excluded_objects": [] }));
        u1.state = "complete".into();
    });
    let list = board.objects("u1", PHONE).unwrap();
    assert_eq!(
        (&list["can_skip"], &list["reason"], &list["objects"]),
        (&json!(false), &json!("not_printing"), &json!([]))
    );
    assert_eq!(refresh()["reason"], "not_printing");
    assert_eq!(
        code(board.skip("u1", PHONE, &form("A"))),
        (409, "not_printing")
    );
}

#[test]
fn a_command_that_did_nothing_is_not_called_done() {
    let (board, _printer, state) = printing();
    board.objects("u1", PHONE).unwrap();
    state.lock().unwrap().is_deaf = true;
    let asked = board.skip("u1", PHONE, &form("CUBE_ID_0_COPY_0")).unwrap();
    // Meanwhile the printer is told nothing else.
    assert_eq!(
        code(board.skip("u1", PHONE, &form("CUBE_ID_0_COPY_1"))),
        (409, "busy")
    );
    let pause = [("action".to_owned(), "pause".to_owned())];
    assert_eq!(board.control("u1", &pause).unwrap_err().0, 409);
    let job = follow(&board, &asked);
    assert_eq!(
        (&job["state"], &job["error"]),
        (&json!("error"), &json!(NOT_SEEN))
    );
}

/// Klipper runs the script when it gets to it, long after the hub gave up:
/// what it was told is counted as gone until then.
#[test]
fn what_was_told_and_not_seen_is_never_counted_on() {
    let (board, _printer, state) = printing();
    let set = |change: &dyn Fn(&mut mock::U1State)| change(&mut state.lock().unwrap());
    board.objects("u1", PHONE).unwrap();
    board.objects("u1", OTHER).unwrap();
    set(&|u1| u1.script_waits = Some(504));
    let first = "CUBE_ID_0_COPY_0";
    let asked = board.skip("u1", PHONE, &form(first)).unwrap();
    let job = follow(&board, &asked);
    assert_eq!(
        (&job["state"], &job["error"]),
        (&json!("error"), &json!(NOT_SEEN))
    );
    set(&|u1| u1.script_waits = None);
    // The list shows it as there; the two others may not both go.
    let rest = "CUBE_ID_0_COPY_1,BENCHY_3DBENCHY_ID_1_COPY_0";
    let refused = || code(board.skip("u1", OTHER, &form(rest)));
    assert_eq!(refused(), (400, "would_skip_all"));
    // This computer slept for an hour: it is still that print.
    set(&|u1| u1.ran = Some(4200.0));
    board.objects("u1", OTHER).unwrap();
    assert_eq!(refused(), (400, "would_skip_all"));
    // It may be told once more, and one other goes as well.
    board.objects("u1", PHONE).unwrap();
    let asked = board.skip("u1", PHONE, &form(first)).unwrap();
    assert_eq!(follow(&board, &asked)["state"], "done");
    let asked = board.skip("u1", OTHER, &form("CUBE_ID_0_COPY_1"));
    assert_eq!(follow(&board, &asked.unwrap())["state"], "done");

    // Of the next print nothing was told.
    set(&|u1| {
        u1.ran = Some(5.0);
        u1.parts.as_mut().unwrap()["excluded_objects"] = json!([]);
    });
    board.objects("u1", PHONE).unwrap();
    let asked = board.skip("u1", PHONE, &form(rest)).unwrap();
    assert_eq!(follow(&board, &asked)["state"], "done");
    // Nor of one that ended.
    lock(&board.0.state).skips.ended("u1");
    assert!(lock(&board.0.state).skips.0.is_empty());
}

/// One it refused is still there, and is not counted as gone.
#[test]
fn what_the_printer_refused_was_not_told() {
    let (board, _printer, state) = printing();
    board.objects("u1", PHONE).unwrap();
    state.lock().unwrap().script_waits = Some(400);
    let asked = board.skip("u1", PHONE, &form("CUBE_ID_0_COPY_0")).unwrap();
    let job = follow(&board, &asked);
    assert_eq!(job["state"], "error");
    assert_ne!(job["error"], NOT_SEEN);
    let told = &lock(&board.0.state).skips.0;
    assert!(told["u1"].1.is_empty());
}

/// An app that says which print it means is held to that.
#[test]
fn the_word_of_a_print_is_no_word_of_the_next() {
    let (board, _printer, state) = printing();
    let word = |phone| {
        let list = board.objects("u1", phone).unwrap();
        list["print"].as_str().unwrap().to_owned()
    };
    let first = word(PHONE);
    assert_eq!(first, word(OTHER));
    assert!(first.len() == 16);
    let ask = |word: &str| {
        let mut form = form("CUBE_ID_0_COPY_0");
        form.push(("print".into(), word.into()));
        form.push(("dry_run".into(), "1".into()));
        board.skip("u1", PHONE, &form)
    };
    assert!(ask(&first).is_ok() && ask("").is_ok());
    assert_eq!(code(ask("0123456789abcdef")), (409, "stale_list"));
    // The next print of the file: the phone has looked at it, but what was
    // chosen there was chosen before.
    state.lock().unwrap().ran = Some(30.0);
    let second = word(PHONE);
    assert_ne!(first, second);
    assert_eq!(code(ask(&first)), (409, "stale_list"));
    assert!(ask(&second).is_ok());
}

/// Two phones that each leave one, at the same moment.
#[test]
fn two_at_once_never_skip_them_all() {
    let (board, _printer, state) = printing();
    board.objects("u1", PHONE).unwrap();
    board.objects("u1", OTHER).unwrap();
    let ask = |phone, ids: &str| {
        let answer = board.skip("u1", phone, &form(ids));
        answer.map(|job| follow(&board, &job)["state"].clone())
    };
    std::thread::scope(|both| {
        both.spawn(|| ask(PHONE, "CUBE_ID_0_COPY_0,CUBE_ID_0_COPY_1"));
        both.spawn(|| ask(OTHER, "BENCHY_3DBENCHY_ID_1_COPY_0,CUBE_ID_0_COPY_1"));
    });
    let state = state.lock().unwrap();
    let gone = state.parts.as_ref().unwrap()["excluded_objects"]
        .as_array()
        .unwrap();
    assert_eq!(gone.len(), 2, "one of the two was refused: {gone:?}");
}

#[test]
fn objects_go_by_names_a_person_knows() {
    let part = |id: &str| Part {
        id: id.into(),
        ..Part::default()
    };
    let named = |ids: &[&str]| names(&ids.iter().map(|id| part(id)).collect::<Vec<_>>());
    assert_eq!(
        named(&[
            "A_ID_0_COPY_2",
            "A_ID_0_COPY_0",
            "a_id_0_copy_1",
            "A_ID_1_COPY_0"
        ]),
        ["A (3)", "A", "A (2)", "A"]
    );
    assert_eq!(
        named(&[
            "3DBENCHY.STL_ID_0_COPY_0",
            "__ID_0_COPY_0",
            "X_COPY_1",
            "WÜRFEL_ID_3_COPY_0"
        ]),
        ["3dbenchy.stl", "__ID_0_COPY_0", "X_COPY_1", "WÜrfel"]
    );
    assert_eq!(label("A_ID_1_COPY_"), None);
    assert_eq!(label("_ID_1_COPY_2"), None);
    assert_eq!(label("É_COPY_2"), None);
    assert_eq!(
        label("B_ID_1_COPY_0_ID_2_COPY_3"),
        Some(("B_ID_1_COPY_0", 2, 3))
    );
    let mut twice = [part("41"), part("42")];
    for part in &mut twice {
        part.name = Some("Cube.stl".into());
    }
    assert_eq!(names(&twice), ["Cube.stl", "Cube.stl (2)"]);
}

#[test]
fn a_form_is_bounded() {
    let many: Vec<String> = (0..=MOST).map(|n| format!("O{n}")).collect();
    assert_eq!(picked(&many.join(","), true).unwrap_err().message, TOO_MANY);
    assert_eq!(picked(&many[..MOST].join(","), true).unwrap().len(), MOST);
    assert_eq!(
        picked(&"A".repeat(LONGEST + 1), true).unwrap_err().code,
        "bad_ids"
    );
    assert_eq!(picked("A, a ,B", true).unwrap(), ["A", "B"]);
    let mut lists = Lists::default();
    let print = |at| Print {
        file: String::new(),
        ran: None,
        at,
    };
    for n in 0..1000u32 {
        lists.put("p", IpAddr::from(n.to_be_bytes()), print(Instant::now()));
    }
    assert!(lists.shown.len() <= Lists::KEPT);
    lists.keep(|printer| printer != "p");
    assert!(lists.shown.is_empty());
}
