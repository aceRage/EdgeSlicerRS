//! The reference's own checks of a history (tests/libslic3r/
//! test_plate_print_history.cpp), and a hash worked out apart from it.

use std::sync::Arc;

use edge_mesh::Mesh;

use super::*;
use crate::{Extras, PartKept, kept::ObjectKept};

fn at(minute: u32, action: PrintAction, hash: &str) -> PrintEntry {
    PrintEntry {
        uid: format!("{minute:012x}"),
        time_utc: format!("2026-10-05T{:02}:{:02}:00Z", minute / 60, minute % 60),
        action,
        input_hash: hash.into(),
        ..PrintEntry::default()
    }
}

#[test]
fn every_field_is_written_as_the_reference_writes_it_and_read_back() {
    let mut history = PrintHistory::default();
    history.add(PrintEntry {
        uid: "a1b2c3d4e5f6".into(),
        time_utc: "2026-10-05T14:03:22Z".into(),
        utc_offset_min: 120,
        printer_name: "Workshop \"U1\" & <co>".into(),
        printer_model: "Snapmaker U1".into(),
        connection: "snapmaker_lan".into(),
        action: PrintAction::SentAndStarted,
        file_name: "benchy.gcode".into(),
        plate_number: 2,
        plate_name: "Räder".into(),
        title: "Bench".into(),
        time_estimate_s: 3_725,
        filament_g: 12.5,
        input_hash: "00ff".into(),
    });
    let text = concat!(
        r#"{"entries":[{"action":"sent_started","conn":"snapmaker_lan","est_s":3725,"#,
        r#""fil_g":12.5,"file":"benchy.gcode","hash":"00ff","id":"a1b2c3d4e5f6","#,
        r#""model":"Snapmaker U1","off":120,"plate":2,"pname":"Räder","#,
        r#""printer":"Workshop \"U1\" & <co>","t":"2026-10-05T14:03:22Z","title":"Bench"}],"v":1}"#
    );
    assert_eq!(history.text(), text);
    assert_eq!(PrintHistory::read(text), history);
    assert_eq!(history.entries()[0].local_time(), "2026-10-05 16:03");
}

#[test]
fn what_is_not_known_is_not_written() {
    let mut history = PrintHistory::default();
    history.add(PrintEntry {
        time_utc: "2026-10-05T14:03:22Z".into(),
        ..PrintEntry::default()
    });
    let text = r#"{"entries":[{"action":"sent","off":0,"t":"2026-10-05T14:03:22Z"}],"v":1}"#;
    assert_eq!(history.text(), text);
    assert_eq!(PrintHistory::read(text), history);
    assert_eq!(PrintHistory::default().text(), "");
}

#[test]
fn what_cannot_be_read_is_left_out() {
    for text in [
        "",
        "no json",
        "[]",
        "7",
        "{}",
        r#"{"entries":4}"#,
        r#"{"entries":[4,{}]}"#,
    ] {
        assert!(PrintHistory::read(text).is_empty(), "{text}");
    }
    for time in [
        "2026-13-05T14:03:22Z",
        "2026-10-05T24:03:22Z",
        "2026-10-05 14:03:22Z",
        "2026-10-05T14:03:22",
        "2026-10-0é14:03:22Z",
    ] {
        let text = format!(r#"{{"entries":[{{"t":"{time}"}}]}}"#);
        assert!(PrintHistory::read(&text).is_empty(), "{time}");
    }
    let odd = PrintHistory::read(
        r#"{"v":9,"entries":[{"t":"2026-10-05T14:03:22Z","action":"beamed","off":9000,
            "plate":-3,"est_s":1.5,"fil_g":-2,"printer":7}]}"#,
    );
    let [one] = odd.entries() else {
        panic!("{odd:?}")
    };
    assert_eq!(one.action, PrintAction::Sent);
    assert_eq!(one.utc_offset_min, 840);
    assert_eq!((one.plate_number, one.time_estimate_s), (0, 0));
    assert_eq!((one.filament_g, one.printer_name.as_str()), (0.0, ""));
}

#[test]
fn the_newest_fifty_are_kept_in_order_of_time() {
    let mut history = PrintHistory::default();
    for minute in (0..60).rev() {
        history.add(at(minute, PrintAction::Sent, ""));
    }
    assert_eq!(history.entries().len(), PrintHistory::MOST);
    assert_eq!(history.entries()[0], at(10, PrintAction::Sent, ""));
    assert_eq!(history.entries()[49], at(59, PrintAction::Sent, ""));
    // Of one time, in the order they came.
    history.add(at(59, PrintAction::Exported, ""));
    assert_eq!(history.entries()[49].action, PrintAction::Exported);
    assert_eq!(history.entries()[48].action, PrintAction::Sent);
}

#[test]
fn an_export_is_no_send() {
    let mut history = PrintHistory::default();
    history.add(at(1, PrintAction::Exported, "aa"));
    assert!(history.last_sent().is_none());
    assert!(!history.changed_since_sent("bb"));
    history.add(at(2, PrintAction::UploadedOnly, "aa"));
    history.add(at(3, PrintAction::Exported, "bb"));
    assert_eq!(
        history.last_sent().unwrap().action,
        PrintAction::UploadedOnly
    );
    assert!(history.changed_since_sent("bb"));
    assert!(!history.changed_since_sent("aa"));
    // Not known, now or then.
    assert!(!history.changed_since_sent(""));
    history.add(at(4, PrintAction::Sent, ""));
    assert!(!history.changed_since_sent("bb"));
}

#[test]
fn times_show_on_the_clock_they_were_done_by() {
    let shown = |time: &str, offset: i32| {
        PrintEntry {
            time_utc: time.into(),
            utc_offset_min: offset,
            ..PrintEntry::default()
        }
        .local_time()
    };
    assert_eq!(shown("2026-12-31T23:30:00Z", 60), "2027-01-01 00:30");
    assert_eq!(shown("2028-03-01T00:10:00Z", -30), "2028-02-29 23:40");
    assert_eq!(shown("1970-01-01T00:00:00Z", 0), "1970-01-01 00:00");
    assert_eq!(shown("yesterday", 0), "");
}

fn cube(extras: Option<Extras>) -> Object {
    let mesh = Mesh::from_triangle_soup(edge_mesh::primitives::cuboid([0.0; 3], [10.0; 3]));
    let kept = PartKept {
        extras: extras.map(Arc::new),
        ..PartKept::default()
    };
    Object {
        id: 1,
        name: Some("cube".into()),
        filament: Some(1),
        parts: vec![Part {
            name: None,
            kind: PartKind::Normal,
            filament: 1,
            own_filament: None,
            mesh: Arc::new(mesh),
            paint: None,
            seam: None,
            transform: Transform::IDENTITY,
            decoration: false,
            text: None,
            svg: None,
            kept: Some(Arc::new(kept)),
        }],
        instances: Vec::new(),
        kept: Some(Arc::new(
            ObjectKept::default().with_setting("layer_height", "0.3"),
        )),
    }
}

fn placed(scale: f64, to: [f64; 3]) -> Transform {
    Transform::scaling(scale).then(&Transform::translation(to))
}

/// The number is worked out from the reference's recipe by a program of
/// its own.
#[test]
fn the_fingerprint_is_the_references() {
    let extras: Extras = vec![
        (0, r#" paint_color="4""#.into()),
        (5, r#" paint_color="0FC""#.into()),
    ];
    let cube = cube(Some(extras));
    let at = placed(2.0, [30.0, 40.25, 0.0]);
    assert_eq!(fingerprint([(&cube, at)]), "27ef1e92c3cd0161");
}

#[test]
fn the_fingerprint_follows_what_is_on_the_plate() {
    let own = cube(None);
    let home = placed(1.0, [20.0, 30.0, 0.0]);
    let base = fingerprint([(&own, home)]);
    assert_eq!(base.len(), 16);
    for other in [
        placed(1.0, [25.0, 30.0, 0.0]),
        placed(1.5, [20.0, 30.0, 0.0]),
    ] {
        assert_ne!(fingerprint([(&own, other)]), base);
    }
    let mut named = own.clone();
    named.name = Some("another".into());
    named.filament = None;
    assert_eq!(fingerprint([(&named, home)]), base);
    let mut coloured = own.clone();
    coloured.filament = Some(2);
    assert_ne!(fingerprint([(&coloured, home)]), base);
    // The only part's filament is its object's.
    let mut on_part = own.clone();
    on_part.parts[0].own_filament = Some(2);
    assert_eq!(
        fingerprint([(&on_part, home)]),
        fingerprint([(&coloured, home)])
    );
    let mut set = own.clone();
    set.kept = Some(Arc::new(
        ObjectKept::default().with_setting("layer_height", "0.2"),
    ));
    assert_ne!(fingerprint([(&set, home)]), base);
    let away = placed(1.0, [60.0, 30.0, 0.0]);
    let two = fingerprint([(&own, home), (&coloured, away)]);
    assert_ne!(two, base);
    assert_eq!(fingerprint([(&coloured, away), (&own, home)]), two);
    assert_eq!(fingerprint([]), "");
}
