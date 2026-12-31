//! Skipping objects on a Bambu Lab printer, against the mock bridge.

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use serde_json::json;

use super::{Bambu, is_on};
use crate::{
    device::{
        Device,
        parts::{Cannot, Parts, Skipping},
    },
    ultranet::{
        client::{Client, Session, Timeouts},
        machine::{Machine, Told},
        mock::{Mock, Setup},
        sent_parts::{SentJob, SentPart},
    },
};

fn printing(mock: &Mock) -> Bambu {
    {
        let mut seen = mock.seen.lock().unwrap();
        (seen.state, seen.subtask) = ("RUNNING".into(), "two boats".into());
    }
    let setup = mock.setup.lock().unwrap().clone();
    let client = Client::new(mock.launcher(), None, Timeouts::default());
    client.set_codes(vec![setup.code.clone()]);
    let session = client.connect(&setup.serial, "127.0.0.1", &setup.code);
    assert_eq!(session.unwrap(), Session::Connected);
    let bambu = Bambu {
        client: Arc::new(client),
        dev_id: setup.serial,
        hms_dir: None,
        language: "en".into(),
    };
    until(|| bambu.machine().is_ok_and(|m| is_on(&m)));
    bambu
}

fn until(mut ready: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(10);
    while !ready() {
        assert!(Instant::now() < end, "it did not come to that");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// The app sends a plate, and it begins; the printer says no more of it than
/// that until it is asked.
fn sent(mock: &Mock, bambu: &Bambu, numbers: &[i64], labelled: bool) {
    mock.report(json!({ "gcode_state": "FINISH" }));
    until(|| !is_on(&bambu.machine().unwrap()));
    bambu.client.starts(&bambu.dev_id, "two boats");
    mock.report(json!({ "gcode_state": "PREPARE" }));
    mock.report(json!({ "gcode_state": "RUNNING" }));
    until(|| is_on(&bambu.machine().unwrap()));
    let part = |number: &i64| SentPart {
        number: *number,
        name: "Boat".into(),
        outline: vec![[10.0, 10.0], [30.0, 10.0], [30.0, 50.0]],
    };
    bambu.client.sent_jobs(vec![SentJob {
        dev_id: bambu.dev_id.clone(),
        name: "two boats.gcode.3mf".into(),
        plate: 1,
        started: true,
        labelled,
        layers: Some(120),
        parts: numbers.iter().map(part).collect(),
        ..SentJob::default()
    }]);
    until(|| {
        let waits = |why: &Cannot| why.code == "printer_error";
        !bambu.parts().is_err_and(|why| waits(&why))
    });
}

fn why(said: Result<Parts, Cannot>) -> (u16, &'static str) {
    let cannot = said.unwrap_err();
    (cannot.status, cannot.code)
}

#[test]
fn an_object_is_skipped_by_its_number_and_only_of_a_plate_the_app_sent() {
    let mock = Mock::new(Setup::default());
    let bambu = printing(&mock);
    assert_eq!(why(bambu.parts()), (409, "not_from_edgeslicer"));
    sent(&mock, &bambu, &[41, 57], false);
    assert_eq!(why(bambu.parts()), (409, "labels_off"));
    let many: Vec<i64> = (1..=65).collect();
    sent(&mock, &bambu, &many, true);
    assert_eq!(why(bambu.parts()), (501, "unsupported"));

    sent(&mock, &bambu, &[41, 57], true);
    let before = bambu.parts().unwrap();
    assert_eq!((before.source, before.printing), ("bambu", true));
    assert_eq!(before.all[1].id, "57");
    assert_eq!(before.all[1].name.as_deref(), Some("Boat"));
    assert_eq!(before.all[1].center, Some([20.0, 30.0]));
    bambu.skip(&["57".into()]).unwrap();
    until(|| bambu.parts().unwrap().all[1].skipped);
    let now = bambu.parts().unwrap();
    assert!(!now.all[0].skipped && before.job.is(&now.job));
    let m = bambu.machine().unwrap();
    let can = Skipping::Can {
        total: 2,
        skipped: 1,
    };
    assert_eq!(bambu.skipping(&m), can);
    let messages = mock.seen.lock().unwrap().messages.clone();
    let command = messages
        .iter()
        .find(|m| m["print"]["command"] == "skip_objects");
    assert_eq!(command.unwrap()["print"]["obj_list"], json!([57]));

    // Sent again it is another print, with nothing left out, though the
    // printer said nothing of that until it was asked: once.
    let asked = || {
        let seen = mock.seen.lock().unwrap();
        let all = seen.messages.iter();
        all.filter(|m| m["pushing"]["command"] == "pushall").count()
    };
    let so_far = asked();
    mock.seen.lock().unwrap().skipped.clear();
    sent(&mock, &bambu, &[41, 57], true);
    let again = bambu.parts().unwrap();
    assert!(!again.all[1].skipped && !before.job.is(&again.job));
    assert_eq!(asked(), so_far + 1);

    // Another file of that name, by its layers.
    mock.report(json!({ "total_layer_num": 77 }));
    until(|| bambu.parts().is_err());
    assert_eq!(why(bambu.parts()), (409, "not_from_edgeslicer"));
    mock.report(json!({ "total_layer_num": 120 }));
    until(|| bambu.parts().is_ok());
    // And started once more, at the printer or by another program.
    mock.report(json!({ "gcode_state": "FINISH" }));
    until(|| !bambu.parts().unwrap().printing);
    mock.report(json!({ "gcode_state": "PREPARE", "layer_num": 0 }));
    mock.report(json!({ "gcode_state": "RUNNING" }));
    until(|| is_on(&bambu.machine().unwrap()));
    assert_eq!(why(bambu.parts()), (409, "not_from_edgeslicer"));
}

#[test]
fn a_printer_that_cannot_or_takes_no_commands_says_so() {
    for setup in [
        Setup {
            skips: false,
            ..Setup::default()
        },
        Setup {
            secured: true,
            ..Setup::default()
        },
    ] {
        let mock = Mock::new(setup);
        let bambu = printing(&mock);
        sent(&mock, &bambu, &[41, 57], true);
        assert_eq!(why(bambu.parts()), (501, "unsupported"));
        let m = bambu.machine().unwrap();
        assert!(matches!(bambu.skipping(&m), Skipping::Cannot(_)));
        if m.secured == Some(true) {
            assert!(bambu.skip(&["41".into()]).is_err());
        }
    }
}

#[test]
fn what_was_left_out_goes_with_its_print_and_a_new_session_begins_anew() {
    let mut m = Machine::default();
    let read = |m: &mut Machine, mut print: serde_json::Value| {
        print["command"] = json!("push_status");
        m.read(&json!({ "print": print }).to_string());
    };
    // Bit 49 of `fun`.
    let on = json!({ "gcode_state": "RUNNING", "subtask_name": "a", "job_id": 5, "fun": "2000000000000", "s_obj": [3, "4"], "plate_idx": 2 });
    read(&mut m, on);
    assert_eq!(
        (m.skips, &m.skipped[..], m.plate),
        (true, &[3, 4][..], Some(2))
    );
    assert_eq!((m.told.skipped, m.told.layer), (true, false));
    let print = m.print;
    read(
        &mut m,
        json!({ "mc_percent": 5, "gcode_file": "/data/Metadata/plate_2.gcode" }),
    );
    assert_eq!((m.print, m.skipped.len()), (print, 2));
    // Another name while it prints: another print, though no end was seen.
    read(&mut m, json!({ "subtask_name": "b", "s_obj": [9] }));
    assert_eq!((&m.skipped[..], m.plate), (&[9][..], None));
    assert_ne!(m.print, print);
    read(&mut m, json!({ "job_id": 6, "total_layer_num": 8 }));
    let told = Told {
        total_layers: true,
        ..Told::default()
    };
    assert!(m.skipped.is_empty() && m.told == told);
    let print = m.print;
    m.connected();
    assert!(!m.skips && m.print != print);
}
