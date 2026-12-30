//! The cases of the reference's tests/slic3rutils/multiace_loadout_tests.cpp,
//! and what is told of answers that are not understood. The printer is a mock
//! on 127.0.0.1.

use serde_json::json;

use super::*;
use crate::hosts::mock::{Got, Printer};

/// Two changers: unit 0 slots 0 and 2 known, unit 1 slot 3; a hand-fed head.
pub const LIVE: &str = r##"{
  "live_slots": [
    {"ace": 0, "slot": 0, "material": "pla",  "color": "#FF8800"},
    {"ace": 0, "slot": 2, "material": "PETG", "color": "1188ff"},
    {"ace": 1, "slot": 3, "material": "PLA",  "color": [10, 20, 30]}
  ],
  "head_ctx": {
    "mode": "multi",
    "manual_heads": [{"head": 2, "material": "TPU", "color": "#000000"}],
    "head_nozzles": {"0": 0.4, "1": 0.4, "2": 0.4, "3": 0.6},
    "connected_aces": [0, 1],
    "some_future_key": {"x": 1}
  },
  "cost_params": {}
}"##;

/// How they are known, a brand, labels of earlier prints and an empty slot.
pub const DASHBOARD: &str = r##"{
  "display_index_base": 1,
  "mode": "multi",
  "aces": [
    {"idx": 0, "connected": true, "slots": [
      {"idx": 0, "state": "ready", "source": "rfid", "material": "PLA", "color": "#ff8800", "brand": "Anycubic", "subtype": "Silk"},
      {"idx": 1, "state": "ready", "source": "derived", "material": "ABS", "color": "#ffffff"},
      {"idx": 2, "state": "ready", "source": "override", "material": "PETG", "color": "#1188ff"},
      {"idx": 3, "state": "empty", "material": "PLA", "color": "#123456"}
    ]},
    {"idx": 1, "connected": true, "slots": [
      {"idx": 0, "state": "ready", "material": "ASA"},
      {"idx": 3, "state": "ready", "source": "rfid", "material": "PLA"}
    ]},
    {"idx": 2, "connected": false, "slots": [
      {"idx": 0, "state": "ready", "source": "derived", "material": "PLA", "color": "#00ff00"}
    ]}
  ],
  "toolheads": [{"idx": 0, "feeder": false, "material": "PLA", "color": "#ff8800"}]
}"##;

fn known(loadout: &Loadout) -> Vec<usize> {
    (0..TOOLS)
        .filter(|at| loadout.tools[*at].reliable())
        .collect()
}

fn hints(loadout: &Loadout) -> Vec<usize> {
    (0..TOOLS).filter(|at| loadout.tools[*at].hint()).collect()
}

#[test]
fn a_slot_is_the_tool_the_preset_has_for_it() {
    let of = |unit, slot| tool_of(Some(unit), Some(slot));
    assert_eq!(
        [of(0, 0), of(0, 3), of(1, 0), of(3, 3)],
        [Some(4), Some(7), Some(8), Some(19)]
    );
    assert_eq!([of(4, 0), of(0, 4), of(-1, 0)], [None; 3]);
    assert_eq!((slot_of(3), slot_of(9)), (None, Some((1, 1))));
}

#[test]
fn colours_are_read_in_every_form() {
    for (said, colour) in [
        (json!("#26A69A"), Some("#26a69a")),
        (json!("26a69a"), Some("#26a69a")),
        (json!("#26a69aff"), Some("#26a69a")),
        (json!("#fa0"), Some("#ffaa00")),
        (json!("[255, 0, 16]"), Some("#ff0010")),
        (json!([10, 20, 30]), Some("#0a141e")),
        (json!(""), None),
        (json!("red"), None),
        (json!("#12345"), None),
        (json!("[300, 0, 0]"), None),
        (json!([1, 2]), None),
        (json!(12), None),
    ] {
        assert_eq!(colour_of(&said).as_deref(), colour, "{said}");
    }
}

#[test]
fn the_two_answers_make_the_tools() {
    let all = parse(LIVE, Some(DASHBOARD)).unwrap();
    assert_eq!(
        (all.mode.as_str(), all.base, all.state_read),
        ("multi", 1, true)
    );
    assert!(all.odd.is_empty(), "{:?}", all.odd);
    // Of its tag, with what only the dashboard has.
    let first = &all.tools[4];
    assert_eq!(first.source, Some(Source::Rfid));
    assert_eq!(
        [&first.material, &first.colour, &first.brand, &first.subtype],
        ["PLA", "#ff8800", "Anycubic", "Silk"]
    );
    assert_eq!(all.tools[6].source, Some(Source::Override));
    assert_eq!(all.tools[11].colour, "#0a141e");
    // A label of an earlier print, and one without a word on how: hints. The
    // unit that is off gives none.
    assert_eq!(hints(&all), [5, 8]);
    assert_eq!(all.tools[5].material, "ABS");
    // An empty slot's old label is not a spool.
    assert_eq!((all.tools[7].source, all.tools[7].empty), (None, true));
    // Only the head fed by hand has a spool of its own.
    assert_eq!(all.tools[2].source, Some(Source::HandFed));
    assert_eq!(all.tools[2].material, "TPU");
    assert_eq!(known(&all), [2, 4, 6, 11]);
}

#[test]
fn without_the_dashboard_there_are_the_known_slots() {
    for state in [None, Some("<html>oops</html>"), Some("[]")] {
        let all = parse(LIVE, state).unwrap();
        assert!(!all.state_read);
        assert_eq!(all.tools[4].source, Some(Source::Known));
        assert_eq!(all.tools[4].brand, "");
        assert_eq!((known(&all).len(), hints(&all).len()), (4, 0));
    }
    for live in ["", "<html>nope</html>", "[1,2,3]"] {
        assert_eq!(parse(live, None), None);
    }
}

/// The reference passes over all of this; here it is told, by its place.
#[test]
fn what_is_not_understood_is_told() {
    let all = parse("{}", None).unwrap();
    assert_eq!(all.odd, ["head_ctx", "live_slots"]);
    assert!(known(&all).is_empty());

    let all = parse(
        r##"{
          "live_slots": [
            {"ace": 0, "slot": 1, "material": "PLA", "color": "#111111"},
            {"ace": 0, "slot": 1, "material": "PETG", "color": "#222222"},
            {"ace": 7, "slot": 0, "material": "PLA"},
            {"ace": "1", "slot": "2", "material": "PLA", "color": 12},
            {"ace": 0, "material": "PLA"},
            "garbage",
            {"ace": 3, "slot": 3, "material": null, "color": "#abcdef"},
            {"ace": 4294967296, "slot": 0, "material": "PLA"}
          ],
          "head_ctx": "not an object"
        }"##,
        Some(r#"{"aces": "nope", "toolheads": 5, "display_index_base": 7}"#),
    )
    .unwrap();
    // The first of two stands; a number may be a string.
    assert_eq!(all.tools[5].colour, "#111111");
    assert_eq!(known(&all), [5, 10, 19]);
    assert_eq!(all.tools[10].colour, "");
    assert_eq!(all.tools[19].material, "");
    assert_eq!(all.base, 1);
    // 4294967296 is not unit 0, which it is in the reference's `int`.
    assert_eq!(
        all.odd,
        [
            "head_ctx",
            "live_slots[1]",
            "live_slots[2]",
            "live_slots[3]: color 12",
            "live_slots[4]",
            "live_slots[5]",
            "live_slots[7]",
            "display_index_base 7",
            "aces",
            "toolheads",
        ]
    );

    let all = parse(
        r#"{"live_slots": [{"ace": 0, "slot": 0, "material": "PLA"}],
            "head_ctx": {"mode": "turbo", "connected_aces": [0, 5]}}"#,
        Some(
            r#"{"aces": [{"slots": [{"state": "empty"}, {"source": "guess", "material": "PLA"}]}, {"idx": 9}]}"#,
        ),
    )
    .unwrap();
    assert_eq!((known(&all), hints(&all)), (vec![4], vec![5]));
    assert_eq!(
        all.odd,
        [
            "mode turbo",
            "connected_aces",
            "aces[0].slots[0]: state empty",
            "aces[0].slots[1]: source guess",
            "aces[1]"
        ]
    );
}

#[test]
fn lists_may_be_objects_by_number() {
    let all = parse(
        r#"{"live_slots": [], "head_ctx": {"mode": "HEAD", "connected_aces": null}}"#,
        Some(
            r#"{"display_index_base": 0, "aces": {"1": {"slots": {"2": {"status": "ready",
                "source": "derived", "material": "petg", "color": [0, 0, 255]}}}}}"#,
        ),
    )
    .unwrap();
    assert_eq!((all.mode.as_str(), all.base), ("head", 0));
    assert_eq!(hints(&all), [10]);
    assert_eq!(
        [&all.tools[10].material, &all.tools[10].colour],
        ["PETG", "#0000ff"]
    );
}

#[test]
fn heads_on_their_side_feeder_have_spools_of_their_own() {
    let all = parse(
        r##"{"live_slots": [], "head_ctx": {"mode": "head", "head_ace": {"0": 0},
             "feeders": [3, 2, {"head": 1, "material": "PA", "color": "#808080"}]}}"##,
        Some(
            r##"{"toolheads": [{"idx": 3, "feeder": true, "material": "PLA", "color": "#ff0000"}]}"##,
        ),
    )
    .unwrap();
    assert_eq!(known(&all), [1, 3]);
    assert_eq!(all.tools[1].material, "PA");
    assert_eq!(all.tools[3].colour, "#ff0000");
    // Head 2 is on its feeder too, which does not say what it holds.
    assert_eq!(
        [0, 1, 2, 3].map(|at| all.tools[at].own),
        [false, true, true, true]
    );
}

#[test]
fn the_version_is_read_as_written() {
    for (body, version) in [
        (r#"{"version": "1.97b"}"#, "1.97b"),
        (r#""1.95""#, "1.95"),
        ("1.90", "1.90"),
        ("<html>404</html>", ""),
        ("", ""),
        ("{}", ""),
    ] {
        assert_eq!(version_of(body), version);
    }
}

/// A printer that answers what it is given, 404 to the rest.
pub fn printer(routes: &'static [(&'static str, u16, &'static str)]) -> Printer {
    Printer::start(
        Box::new(move |got: &Got, _: &[Got]| {
            (routes.iter())
                .find(|(path, ..)| got.url == format!("/{path}"))
                .map_or(
                    (404, r#"{"detail": "Not Found"}"#.into()),
                    |(_, status, body)| (*status, (*body).into()),
                )
        }),
        None,
    )
}

fn asked(printer: &Printer) -> Result<Loadout, String> {
    read(&printer.address(), "", Timeouts::default())
}

#[test]
fn three_gets_read_it() {
    let printer = printer(&[
        (VERSION, 200, r#"{"version": "1.97b"}"#),
        (LIVEDATA, 200, LIVE),
        (STATE, 200, DASHBOARD),
    ]);
    let all = asked(&printer).unwrap();
    assert_eq!(all.version, "1.97b");
    assert_eq!(known(&all).len(), 4);
    let got: Vec<(String, String)> = (printer.got().iter())
        .map(|got| (got.method.clone(), got.url.clone()))
        .collect();
    let wanted = [VERSION, LIVEDATA, STATE].map(|path| ("GET".to_owned(), format!("/{path}")));
    assert_eq!(got, wanted);
}

#[test]
fn what_goes_wrong_is_said() {
    let said = |routes| {
        let printer = printer(routes);
        (asked(&printer).unwrap_err(), printer.got().len())
    };
    let (old, asked_of) = said(&[(VERSION, 200, r#"{"version": "1.10"}"#)]);
    assert!(old.contains("is too old to report its spools"), "{old}");
    assert_eq!(asked_of, 2);
    let (none, _) = said(&[]);
    assert!(none.starts_with("There is no multiACE at"), "{none}");
    const FAILING: &str = r#"{"detail": "klippy not ready"}"#;
    assert_eq!(
        said(&[(VERSION, 200, "1.97"), (LIVEDATA, 503, FAILING)]).0,
        "multiACE did not report its spools (HTTP 503). multiACE says: klippy not ready"
    );
    let (manual, _) = said(&[(VERSION, 200, "1.97"), (LIVEDATA, 409, "")]);
    assert!(manual.contains("a head is set to manual"), "{manual}");
    let (page, _) = said(&[(VERSION, 200, "1.97"), (LIVEDATA, 200, "<html>oops</html>")]);
    assert!(
        page.contains("sent an answer EdgeSlicer cannot read"),
        "{page}"
    );
    let (normal, _) = said(&[
        (VERSION, 200, "1.97"),
        (
            LIVEDATA,
            200,
            r#"{"live_slots": [], "head_ctx": {"mode": "normal"}}"#,
        ),
    ]);
    assert!(normal.starts_with("multiACE is in normal mode"), "{normal}");

    // Without the dashboard only the hints are missing.
    let half = printer(&[
        (VERSION, 200, "1.97"),
        (LIVEDATA, 200, LIVE),
        (STATE, 500, "boom"),
    ]);
    let all = asked(&half).unwrap();
    assert_eq!(
        (all.state_read, known(&all).len(), hints(&all).len()),
        (false, 4, 0)
    );

    // Nobody at the address: a port that was free a moment ago.
    let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = free.local_addr().unwrap().to_string();
    drop(free);
    let nobody = read(&address, "", Timeouts::default()).unwrap_err();
    assert!(
        nobody.starts_with("Could not reach multiACE at"),
        "{nobody}"
    );
}

/// Nothing is asked of an address that is none, or a vendor's cloud's.
#[test]
fn only_an_address_of_a_printer_is_read() {
    let said = |typed: &str| read(typed, "", Timeouts::default()).unwrap_err();
    assert_eq!(said(" "), "Enter the printer's IP address or host name.");
    assert!(said("ftp://u1").starts_with("This is not an address EdgeSlicer can read from."));
    for cloud in [
        "broker.snapmaker.com",
        "https://a.iot.region.example:8883/x",
    ] {
        assert!(
            said(cloud).starts_with("This is a cloud address"),
            "{cloud}"
        );
    }
    assert!(!is_cloud("http://notsnapmaker.com"));
}

// ---- what Device shows (tests/slic3rutils/multiace_device_tests.cpp) ----

const INBOX: &str = "multiace/api/preflight/inbox";

/// Multi mode, two units connected, head 2 fed by hand, a 0.6 nozzle on head 3.
pub const DEVICE_LIVE: &str = r##"{
  "live_slots": [
    {"ace": 0, "slot": 0, "material": "PLA",  "color": "#ff8800"},
    {"ace": 1, "slot": 3, "material": "PETG", "color": "#000080"}
  ],
  "head_ctx": {
    "mode": "multi",
    "head_ace": {"0": 0, "1": 1, "2": 2, "3": 3},
    "ace_heads": [0, 1, 2, 3],
    "manual_heads": [{"head": 2, "material": "TPU", "color": "#000000"}],
    "head_nozzles": {"0": 0.4, "1": 0.4, "2": 0.4, "3": 0.6},
    "connected_aces": [0, 1]
  }
}"##;

pub const DEVICE_STATE: &str = r##"{
  "display_index_base": 1,
  "aces": [
    {"idx": 0, "connected": true, "protocol": "ace2", "humidity": 31.6, "temp": 41,
     "dryer": {"status": "drying", "target_temp": 55}, "unit_name": "Left shelf",
     "slots": [
        {"idx": 0, "state": "ready", "source": "rfid", "material": "PLA", "color": "#ff8800", "brand": "Anycubic"},
        {"idx": 1, "state": "empty"},
        {"idx": 2, "state": "ready", "source": "derived", "material": "ABS", "color": "#ffffff"},
        {"idx": 3, "state": "loading"}
     ]},
    {"idx": 1, "connected": true, "humidity": null, "dryer": {},
     "slots": [
        {"idx": 3, "state": "ready", "source": "override", "material": "PETG", "color": "#000080"}
     ]}
  ],
  "toolheads": [
    {"idx": 0, "ace": 0, "slot": 0, "source": "rfid"},
    {"idx": 1, "ace": null, "slot": null},
    {"idx": 2, "manual": true, "material": "TPU", "color": "#000000"},
    {"idx": 3, "ace": 1, "slot": 3, "load_failed": true}
  ]
}"##;

fn looked(printer: &Printer) -> Look {
    look(&printer.address(), "", Timeouts::default()).unwrap()
}

fn feeds(all: &Loadout) -> [Feed; 4] {
    [0, 1, 2, 3].map(|head| all.feed(head))
}

#[test]
fn the_units_and_heads_of_multi_mode() {
    let printer = printer(&[
        (VERSION, 200, r#"{"version": "1.97"}"#),
        (LIVEDATA, 200, DEVICE_LIVE),
        (STATE, 200, DEVICE_STATE),
        (
            INBOX,
            200,
            r#"{"pending": true, "name": "benchy.gcode", "size": 1234}"#,
        ),
    ]);
    let seen = looked(&printer);
    // Four GETs and nothing else, the inbox last.
    let got = printer.got();
    let wanted = [VERSION, LIVEDATA, STATE, INBOX].map(|path| format!("/{path}"));
    assert_eq!(printer.asked().len(), 4);
    assert!(got.iter().all(|got| got.method == "GET"));
    assert_eq!(
        got.iter().map(|got| &got.url).collect::<Vec<_>>(),
        wanted.iter().collect::<Vec<_>>()
    );
    assert_eq!(seen.inbox, Inbox::Waiting("benchy.gcode".into()));

    let all = seen.loadout.unwrap();
    assert!(all.odd.is_empty(), "{:?}", all.odd);
    // Units 2 and 3 are not there and report nothing.
    assert_eq!(all.cards().collect::<Vec<_>>(), [0, 1]);
    assert_eq!(
        all.units[0],
        Unit {
            listed: true,
            connected: Some(true),
            humidity: Some(31.6),
            temperature: Some(41.0),
            dryer: "drying".into(),
            name: "Left shelf".into(),
        }
    );
    assert_eq!(
        (all.units[1].humidity, all.units[1].dryer.as_str()),
        (None, "")
    );
    let slots = all.slots(0);
    assert_eq!(slots[0].source, Some(Source::Rfid));
    assert!(slots[1].empty && slots[2].hint());
    // A slot that is being loaded is neither known nor empty.
    assert_eq!((slots[3].source, slots[3].empty), (None, false));
    assert_eq!(slots[3].status, "loading");
    assert_eq!(all.slots(1)[3].source, Some(Source::Override));

    use Feed::{AnyUnit, HandFed};
    assert_eq!(feeds(&all), [AnyUnit, AnyUnit, HandFed, AnyUnit]);
    assert_eq!(all.heads[0].loaded, Some((0, 0)));
    assert_eq!(all.heads[1].loaded, None);
    assert!(all.heads[3].failed && !all.heads[0].failed);
    assert_eq!(all.heads[3].nozzle, Some(0.6));
}

/// `head_ace` names a unit for every head, those on a side feeder too: only
/// `ace_heads` says which are fed by it.
#[test]
fn in_head_mode_the_wiring_is_ace_heads_and_then_head_ace() {
    let of = |context: &str, state: &str| {
        let live = format!(r#"{{"live_slots": [], "head_ctx": {{"mode": "head", {context}}}}}"#);
        parse(&live, Some(state)).unwrap()
    };
    use Feed::{HandFed, SideFeeder, Unit, Unknown};
    let whole = r#""head_ace": {"0": 1, "1": 0, "2": 2, "3": 3}"#;
    // Head 2's side feeder is empty, so `feeders` leaves it out.
    let feeders = r##""feeders": [{"head": 3, "material": "PETG", "color": "#123456"}]"##;
    let all = of(&format!(r#"{whole}, "ace_heads": [0, 1], {feeders}"#), "{}");
    assert_eq!(feeds(&all), [Unit(1), Unit(0), SideFeeder, SideFeeder]);
    assert_eq!(all.tools[3].colour, "#123456");
    assert!(all.odd.is_empty(), "{:?}", all.odd);
    // A multiACE without the list: as the reference reads it.
    let all = of(r#""head_ace": {"0": 1, "1": 0}"#, "{}");
    assert_eq!(feeds(&all), [Unit(1), Unit(0), Unknown, Unknown]);
    // An empty one names no head, and only what is flagged is known.
    let flags = r#"{"toolheads": [{"idx": 0, "feeder": true}, {"idx": 1, "manual": true}]}"#;
    let all = of(&format!(r#"{whole}, "ace_heads": []"#), flags);
    assert_eq!(feeds(&all), [SideFeeder, HandFed, Unknown, Unknown]);
    // What is no head or no unit is told.
    let all = of(
        r#""head_ace": {"0": 7, "9": 0}, "ace_heads": [0, 4], "head_nozzles": {"0": "wide", "1": null}"#,
        "{}",
    );
    assert_eq!(feeds(&all), [Unknown; 4]);
    assert_eq!(
        all.odd,
        ["head_ace[0]", "head_ace[9]", "ace_heads", "head_nozzles[0]"]
    );
}

#[test]
fn whether_a_unit_is_there() {
    // Not said of any: only the one with a slot known gets a card.
    let all = parse(
        r##"{"live_slots": [{"ace": 1, "slot": 1, "material": "PLA", "color": "#00ff00"}],
             "head_ctx": {"mode": "head", "connected_aces": null}}"##,
        None,
    )
    .unwrap();
    assert_eq!(all.cards().collect::<Vec<_>>(), [1]);
    assert_eq!(all.units[1].connected, None);

    // One that is off has a card, and no spool of an old label.
    let all = parse(
        r#"{"live_slots": [], "head_ctx": {"mode": "multi", "connected_aces": [0]}}"#,
        Some(
            r#"{"display_index_base": 0, "aces": [
                {"idx": 0, "connected": true, "slots": []},
                {"idx": 1, "connected": false, "slots": [
                    {"idx": 0, "state": "ready", "material": "PLA", "source": "derived"}]}]}"#,
        ),
    )
    .unwrap();
    assert_eq!((all.base, all.cards().collect::<Vec<_>>()), (0, vec![0, 1]));
    assert_eq!(all.units[1].connected, Some(false));
    assert_eq!(all.slots(1)[0].source, None);
}

#[test]
fn the_names_of_the_engines_own_status() {
    let live = r#"{"live_slots": [], "head_ctx": {"mode": "multi"}}"#;
    let all = parse(
        live,
        Some(
            r#"{"head_source": {"0": null, "1": {"ace_index": 0, "slot": 2, "type": "PLA"},
                                "2": {"ace_index": 7, "slot": 0}},
                "aces": [{"idx": 0, "dryer_status": {"status": "drying"}}],
                "toolheads": [{"idx": 3, "source": {"ace": 1, "slot": 1}}]}"#,
        ),
    )
    .unwrap();
    assert_eq!(all.units[0].dryer, "drying");
    let loaded: Vec<_> = all.heads.iter().map(|head| head.loaded).collect();
    assert_eq!(loaded, [None, Some((0, 2)), None, Some((1, 1))]);
    // There is no unit 7: left out, and told.
    assert_eq!(all.odd, ["head_source[2]: ace, slot"]);

    for (dryer, said, odd) in [
        (r#""off""#, "", 0),
        (r#""Heating""#, "Heating", 0),
        (r#"{"status": "stop"}"#, "", 0),
        (r#"{"active": true}"#, "on", 0),
        (r#"{"running": false}"#, "", 0),
        ("true", "on", 0),
        ("false", "", 0),
        ("{}", "", 0),
        ("null", "", 0),
        ("7", "", 1),
        (r#"{"mode": 3}"#, "", 1),
    ] {
        let state = format!(r#"{{"aces": [{{"idx": 0, "dryer": {dryer}}}]}}"#);
        let all = parse(live, Some(&state)).unwrap();
        assert_eq!(
            (all.units[0].dryer.as_str(), all.odd.len()),
            (said, odd),
            "{dryer}"
        );
    }
}

#[test]
fn normal_mode_and_failures_on_device() {
    // Normal mode is an answer here, and no error.
    let normal = printer(&[
        (
            LIVEDATA,
            200,
            r#"{"live_slots": [], "head_ctx": {"mode": "normal", "connected_aces": []}}"#,
        ),
        (INBOX, 200, r#"{"pending": 0}"#),
    ]);
    let seen = looked(&normal);
    assert_eq!(seen.inbox, Inbox::Empty);
    let all = seen.loadout.unwrap();
    assert_eq!((feeds(&all), all.cards().count()), ([Feed::Stock; 4], 0));
    assert!(asked(&normal).unwrap_err().contains("normal mode"));

    // An old one: no loadout, and no inbox.
    let old = printer(&[(VERSION, 200, r#"{"version": "1.10"}"#)]);
    let seen = looked(&old);
    assert!(!seen.unreachable && seen.loadout.unwrap_err().contains("too old"));
    assert_eq!(seen.inbox, Inbox::Missing);

    // Nobody there: the inbox is not asked for.
    let address = {
        let gone = printer(&[]);
        gone.address()
    };
    let seen = look(&address, "", Timeouts::default()).unwrap();
    assert!(seen.unreachable && seen.loadout.is_err());
    assert_eq!(seen.inbox, Inbox::Unknown);
}

#[test]
fn what_the_inbox_says() {
    let of = |status: u16, body: &'static str| {
        let printer = Printer::start(Box::new(move |_, _| (status, body.into())), None);
        let connection = Connection {
            print_host: printer.address(),
            ..Connection::default()
        };
        super::super::inbox(&Http::new(&connection, Timeouts::default()).unwrap())
    };
    assert_eq!(of(200, r#"{"pending": false}"#), Inbox::Empty);
    assert_eq!(of(200, r#"{"pending": 1}"#), Inbox::Waiting(String::new()));
    assert_eq!(of(404, "{}"), Inbox::Missing);
    // A web server that does not take GET, and answers that do not say.
    for (status, body) in [(405, "{}"), (200, "{}"), (200, "<html>"), (500, "")] {
        assert_eq!(of(status, body), Inbox::Unknown, "{status} {body}");
    }
}
