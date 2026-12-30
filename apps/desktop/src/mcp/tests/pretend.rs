//! The pretend printer, from the tool to what the app understood of it.

use serde_json::json;

use super::copy;
use crate::test_mode;

#[test]
fn a_pretend_printer_reports_and_is_told_nothing() {
    // In test mode the session is made with the pretend bridge.
    let copy = test_mode::during(copy);
    assert_eq!(
        copy.done("pretend_printer_state", json!({}))["loaded"],
        false
    );
    assert_eq!(
        copy.code(
            "pretend_printer_report",
            json!({ "report": { "print": {} } })
        ),
        "no_pretend_printer"
    );
    assert_eq!(
        copy.code("pretend_printer_load", json!({ "sample": "p1p" })),
        "invalid_argument"
    );
    for (sample, extruders, units, external) in [
        ("x1c", 1, 1, 1),
        ("a1", 1, 1, 1),
        ("h2d", 2, 3, 2),
        ("h3c", 1, 1, 9),
    ] {
        let printer = copy.done("pretend_printer_load", json!({ "sample": sample }));
        let printer = &printer["printer"];
        assert_eq!(printer["sample"], sample);
        assert_eq!(printer["selected"], true, "{sample}");
        assert_eq!(printer["print_status"], "IDLE", "{sample}");
        assert_eq!(printer["extruders"], extruders, "{sample}");
        assert_eq!(printer["ams"].as_array().unwrap().len(), units, "{sample}");
        assert_eq!(
            printer["external_spools"].as_array().unwrap().len(),
            external,
            "{sample}"
        );
    }
    copy.done("pretend_printer_load", json!({ "sample": "x1c" }));
    let report =
        json!({ "print": { "gcode_state": "RUNNING", "mc_percent": 40, "net": { "x": 1 } } });
    let told = copy.done("pretend_printer_report", json!({ "report": report }));
    assert_eq!(told["printer"]["print_status"], "RUNNING");
    assert_eq!(told["dropped"], json!(["print.net"]));
    // What the Device page would send is noted, and changes nothing.
    let before = copy.done("pretend_printer_state", json!({}))["commands_total"].clone();
    (copy.mcp.session)
        .call("bambu_control", &json!({ "action": "pause" }))
        .unwrap();
    let after = copy.done("pretend_printer_state", json!({}));
    assert!(
        after["commands_total"].as_u64() > before.as_u64(),
        "{after}"
    );
    assert!(
        after["commands"].to_string().contains("print/pause"),
        "{after}"
    );
    assert_eq!(after["printer"]["print_status"], "RUNNING");
    assert_eq!(
        copy.done("pretend_printer_remove", json!({}))["loaded"],
        false
    );
    assert_eq!(
        copy.code("pretend_printer_remove", json!({})),
        "no_pretend_printer"
    );
}
