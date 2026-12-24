//! The preview pictures from the page to the file, through the session.

use std::{path::Path, sync::Arc, time::Duration};

use edge_engine::PictureFormat;

use super::*;

const TWO_COLOURS: &str = "tests/data/support_corpus/twopart_groups.3mf";

fn ask(session: &Arc<Session>, name: &str, args: Value) -> Value {
    session
        .call(name, &args)
        .unwrap_or_else(|error| panic!("{name}: {error}"))
}

/// A project sliced for `machine` with the presets it comes with.
fn sliced(vendor: &str, machine: &str) -> Arc<Session> {
    let reference = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../reference/EdgeSlicer");
    let session = Arc::new(Session::new(Some(reference.join("resources/profiles"))));
    let id = ask(
        &session,
        "project_open",
        json!({ "path": reference.join(TWO_COLOURS) }),
    )["id"]
        .clone();
    let presets = ask(
        &session,
        "presets",
        json!({ "vendor": vendor, "machine": machine }),
    );
    // Any PLA: what the bed that is chosen takes.
    let filament = (presets["filaments"].as_array().unwrap().iter())
        .find(|name| name.as_str().is_some_and(|name| name.contains("PLA")))
        .unwrap();
    ask(
        &session,
        "project_set",
        json!({
            "project": id, "source": "presets", "vendor": vendor, "machine": machine,
            "process": presets["processes"][0], "filaments": [filament, filament], "initial": true,
        }),
    );
    ask(&session, "slice", json!({}));
    loop {
        let status = ask(&session, "status", json!({ "project": id }));
        if status["state"] != "slicing" {
            assert_eq!(status["state"], "done", "{status}");
            return session;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn written(session: &Arc<Session>, call: &str, drawn: &Value) -> (Vec<u8>, Value) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("out.3mf");
    let answer = ask(
        session,
        call,
        json!({ "path": path, "gcode_pictures": drawn, "pictures": {} }),
    );
    (std::fs::read(&path).unwrap(), answer["notes"].clone())
}

/// A picture of one colour, as the page hands it over.
fn pixels(width: usize, height: usize) -> String {
    crate::hosts::base64(&[200, 90, 40, 255].repeat(width * height))
}

#[test]
fn a_u1s_pictures_go_into_every_file_its_gcode_leaves_in() {
    let session = sliced("Snapmaker", "Snapmaker U1 (0.4 nozzle)");
    let asked = ask(&session, "gcode_pictures", json!({}));
    assert_eq!(
        asked,
        json!({ "plates": [{ "plate": 1, "sizes": [[48, 48], [300, 300]] }] })
    );
    assert_eq!(
        ask(&session, "gcode_pictures", json!({ "all": true })),
        asked
    );

    let drawn = json!({ "1": { "48x48": pixels(48, 48), "300x300": pixels(300, 300) } });
    let (without, notes) = written(&session, "export", &json!({}));
    assert_eq!(notes.as_array().unwrap().len(), 2, "{notes}");
    assert_eq!(
        notes[0],
        "thumbnails: the 48x48 preview picture was not drawn and is not in the file"
    );
    let (done, _) = session.done(&json!({})).unwrap();
    assert!(without == done.gcode.as_ref().unwrap().text);

    let (with, notes) = written(&session, "export", &drawn);
    assert_eq!(notes, json!([]));
    let (with, without) = [with, without]
        .map(|text| String::from_utf8(text).unwrap())
        .into();
    // Taken out again, the file is the one without.
    let start = with.find("; THUMBNAIL_BLOCK_START").unwrap();
    let end = "; THUMBNAIL_BLOCK_END\n\n";
    let after = with.rfind(end).unwrap() + end.len();
    assert!(with[..start].ends_with("; HEADER_BLOCK_END\n\n"));
    assert!(format!("{}{}", &with[..start], &with[after..]) == without);
    for size in ["48x48", "300x300"] {
        assert_eq!(
            with.matches(&format!("; thumbnail begin {size} ")).count(),
            1
        );
    }

    // The G-code in the sliced file has them too.
    let (file, notes) = written(&session, "export_sliced", &drawn);
    assert_eq!(notes, json!([]));
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(file)).unwrap();
    let mut inside = String::new();
    std::io::Read::read_to_string(
        &mut archive.by_name("Metadata/plate_1.gcode").unwrap(),
        &mut inside,
    )
    .unwrap();
    assert!(inside.contains("; thumbnail begin 300x300 "));
}

#[test]
fn a_centauri_carbon_asks_for_one_and_a_bambu_for_none() {
    let session = sliced("Elegoo", "Elegoo Centauri Carbon 0.4 nozzle");
    let asked = ask(&session, "gcode_pictures", json!({}));
    assert_eq!(asked["plates"][0]["sizes"], json!([[144, 144]]));
    let (done, _) = session.done(&json!({})).unwrap();
    let wanted = done.sliced.pictures_wanted().unwrap();
    assert_eq!(wanted[0].format, PictureFormat::Png);
    let drawn = json!({ "1": { "144x144": pixels(144, 144) } });
    let (text, notes) = written(&session, "export", &drawn);
    assert_eq!(notes, json!([]));
    assert!(
        String::from_utf8(text)
            .unwrap()
            .contains("; thumbnail begin 144x144 ")
    );

    let session = sliced("BBL", "Bambu Lab X1 Carbon 0.4 nozzle");
    assert_eq!(
        ask(&session, "gcode_pictures", json!({})),
        json!({ "plates": [] })
    );
    let (_, notes) = written(&session, "export", &json!({}));
    assert_eq!(notes, json!([]));
}
