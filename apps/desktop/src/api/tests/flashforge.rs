//! A Flashforge Creator 5 Pro as the page sends to it, against a mock on
//! 127.0.0.1 (`flashforge_mock`).

use super::*;
use crate::hosts::{
    flashforge_mock::{CODE, SERIAL, State, creator_5_pro, flashforge},
    from_base64,
    mock::{Got, Printer},
};

const CREATOR: &str = "Flashforge Creator 5 Pro 0.4 nozzle";

struct Shop {
    session: Arc<Session>,
    printer: Printer,
    state: Arc<Mutex<State>>,
    answers: Mutex<Vec<String>>,
    dir: tempfile::TempDir,
}

impl Shop {
    /// A plate of two filaments sliced for a Creator 5 Pro, red and blue.
    fn new() -> Self {
        let (printer, state) = flashforge(creator_5_pro());
        let dir = tempfile::tempdir().unwrap();
        let session = Arc::new(Session::with_settings(None, Some(dir.path().to_owned())));
        let id = open(&session, SMALL);
        let presets = ask(
            &session,
            "presets",
            json!({ "vendor": "Flashforge", "machine": CREATOR }),
        );
        let filament = (presets["filaments"].as_array().unwrap().iter())
            .find(|name| name.as_str().unwrap().contains("PLA Basic"))
            .unwrap()
            .clone();
        ask(
            &session,
            "project_set",
            json!({
                "project": id, "source": "presets", "vendor": "Flashforge",
                "machine": CREATOR, "process": presets["processes"][0],
                "filaments": [filament, filament], "initial": true,
            }),
        );
        // The second part prints with the second filament.
        let object = ask(&session, "scene", json!({}))["objects"][0].clone();
        ask(
            &session,
            "scene_edit",
            json!({ "project": id, "op": "part_filament", "object": object["id"],
                "parts": [object["part_list"][1]["id"]], "filament": 2 }),
        );
        ask(&session, "slice", json!({}));
        assert_eq!(wait(&session, id)["state"], "done");
        Self {
            session,
            printer,
            state,
            answers: Mutex::default(),
            dir,
        }
    }

    fn call(&self, name: &str, args: Value) -> Result<Value, String> {
        let said = self.session.call(name, &args);
        let text = match &said {
            Ok(value) => value.to_string(),
            Err(error) => error.clone(),
        };
        self.answers.lock().unwrap().push(text);
        said
    }

    fn ask(&self, name: &str, args: Value) -> Value {
        self.call(name, args)
            .unwrap_or_else(|error| panic!("{name}: {error}"))
    }

    fn connected(&self) -> Value {
        self.ask(
            "print_host_set",
            json!({ "add": true, "name": "Workshop", "host_type": "flashforge",
                "print_host": self.printer.address(), "serial": SERIAL, "apikey": CODE }),
        )
    }

    /// The upload of that id, once it is over.
    fn over(&self, id: &Value) -> Value {
        for _ in 0..400 {
            let queue = self.ask("print_queue", json!({}));
            let job = (queue["jobs"].as_array().unwrap().iter())
                .find(|job| job["id"] == *id)
                .unwrap();
            if ["completed", "error", "canceled"].contains(&job["state"].as_str().unwrap()) {
                return job.clone();
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        panic!("the upload does not end");
    }

    fn sent(&self) -> Vec<Got> {
        let mut got = self.printer.got();
        got.retain(|got| got.url == "/uploadGcode");
        got
    }
}

fn mappings(got: &Got) -> Value {
    serde_json::from_slice(&from_base64(got.header("materialMappings").unwrap()).unwrap()).unwrap()
}

#[test]
fn a_creator_5_is_connected_with_its_serial_number_and_check_code() {
    let shop = Shop::new();
    // The preset gives no address.
    let host = shop.ask("print_host", json!({}));
    assert_eq!(host["connection"]["host_type"], "flashforge");
    assert_eq!(host["route"], "flashforge");
    assert_eq!(host["offers"]["flashforge"], true);
    assert_eq!(host["can_send"], false);
    // "Test" with what is typed, which is not kept.
    let typed = |serial: &str, code: &str| {
        shop.ask(
            "print_host_test",
            json!({ "add": true, "host_type": "flashforge",
                "print_host": shop.printer.address(), "serial": serial, "apikey": code }),
        )
    };
    let tested = typed(SERIAL, "00000000");
    assert_eq!(tested["ok"], false);
    assert!(tested["message"].as_str().unwrap().starts_with(
        "Could not connect to Flashforge local API: The printer does not accept this check code."
    ));
    assert!(
        typed(SERIAL, "")["message"]
            .as_str()
            .unwrap()
            .contains("cannot be sent to from this app")
    );
    assert_eq!(typed(SERIAL, CODE)["ok"], true);
    // Without its code it is kept, and why it cannot be sent to is said.
    let half = shop.ask(
        "print_host_set",
        json!({ "add": true, "name": "Half", "host_type": "flashforge",
            "print_host": "127.0.0.1:1", "serial": SERIAL }),
    );
    assert_eq!(half["can_send"], false);
    assert!(half["why_not"].as_str().unwrap().contains("check code"));
    let host = shop.connected();
    let workshop = (host["devices"].as_array().unwrap().iter())
        .find(|one| one["name"] == "Workshop")
        .unwrap()
        .clone();
    assert_eq!(workshop["serial"], SERIAL);
    assert_eq!(workshop["has_api_key"], true);
    let host = shop.ask("print_host_pick", json!({ "device": workshop["id"] }));
    assert_eq!(host["can_send"], true);
    assert_eq!(host["can_start"], true);
    assert_eq!(shop.ask("print_host_test", json!({}))["ok"], true);
    // Changed without typing the code again, it is still there.
    let host = shop.ask(
        "print_host_set",
        json!({ "device": workshop["id"], "name": "Attic" }),
    );
    assert_eq!(host["target"], "Attic");
    assert_eq!(host["connection"]["serial"], SERIAL);
    assert_eq!(shop.ask("print_host_test", json!({}))["ok"], true);
    // The code is in no answer, and not in the list's file.
    for said in shop.answers.lock().unwrap().iter() {
        assert!(!said.contains(CODE), "{said}");
    }
    let kept = std::fs::read_to_string(shop.dir.path().join(crate::hosts::kept::FILE)).unwrap();
    assert!(kept.contains("Attic") && kept.contains(SERIAL) && !kept.contains(CODE));
}

#[test]
fn a_plate_goes_to_a_creator_5_as_its_sliced_file_with_the_slots_chosen() {
    let shop = Shop::new();
    shop.connected();
    let offered = shop.ask("printer_toolheads", json!({}));
    assert_eq!(offered["station"], true);
    assert_eq!(offered["toolheads"].as_array().unwrap().len(), 4);
    assert_eq!(offered["problem"], Value::Null, "{offered}");
    let used: Vec<usize> = (offered["filaments"].as_array().unwrap().iter())
        .filter(|one| one["used"] == true)
        .map(|one| one["index"].as_u64().unwrap() as usize)
        .collect();
    assert_eq!(used, [0, 1]);
    // Two of one material, each its own slot.
    let mut first = [
        offered["mapping"][0].as_i64().unwrap(),
        offered["mapping"][1].as_i64().unwrap(),
    ];
    first.sort_unstable();
    assert_eq!(first, [0, 1]);
    // PLA on the slot with PETG, on the empty one, and without the station.
    let problem = |args: Value| shop.ask("printer_toolheads", args)["problem"].to_string();
    assert!(problem(json!({ "mapping": [2, 0] })).contains("must match the material"));
    assert!(problem(json!({ "mapping": [3, 0] })).contains("a loaded IFS slot"));
    assert!(problem(json!({ "station": false })).contains("Enable IFS"));
    let refused = shop
        .call(
            "print_send",
            json!({ "name": "Gear.gcode", "start": true, "options": { "station": true, "mapping": [2, 0] } }),
        )
        .unwrap_err();
    assert!(refused.contains("must match the material"));
    assert!(shop.sent().is_empty());

    let sent = shop.ask(
        "print_send",
        json!({ "name": "Gear (2).gcode", "start": true,
            "options": { "station": true, "mapping": [1, 0], "leveling": true, "timelapse": true } }),
    );
    let job = shop.over(&sent["id"]);
    assert_eq!(job["state"], "completed", "{job}");
    let got = shop.sent().remove(0);
    for (name, value) in [
        ("printNow", "true"),
        ("levelingBeforePrint", "true"),
        ("timeLapseVideo", "true"),
        ("flowCalibration", "false"),
        ("gcodeToolCnt", "2"),
    ] {
        assert_eq!(got.header(name), Some(value), "{name}");
    }
    let told = mappings(&got);
    assert_eq!(told[0]["toolId"], 0);
    assert_eq!(told[0]["slotId"], 2);
    assert_eq!(told[1]["toolId"], 1);
    assert_eq!(told[1]["slotId"], 1);
    // The file is a sliced one, and its G-code this plate's.
    let (_, name, file) = got.form().remove(0);
    assert_eq!(name.as_deref(), Some("Gear (2).gcode.3mf"));
    let path = shop.dir.path().join("got.gcode.3mf");
    std::fs::write(&path, &file).unwrap();
    let mut zip = zip::ZipArchive::new(std::fs::File::open(&path).unwrap()).unwrap();
    let mut gcode = String::new();
    std::io::Read::read_to_string(
        &mut zip.by_name("Metadata/plate_1.gcode").unwrap(),
        &mut gcode,
    )
    .unwrap();
    assert!(gcode.contains("T1"), "two tools");
    // Print History has it, by its way and without the serial number.
    let history = shop.ask("print_history", json!({})).to_string();
    assert!(
        history.contains("Flashforge") && history.contains("Workshop"),
        "{history}"
    );
    for said in shop.answers.lock().unwrap().iter() {
        assert!(!said.contains(CODE), "{said}");
    }
    assert!(!history.contains(SERIAL));
    assert_eq!(shop.state.lock().unwrap().detail["status"], "heating");
}

#[test]
fn a_file_alone_is_put_on_a_creator_5_and_a_busy_one_takes_none() {
    let shop = Shop::new();
    shop.connected();
    let sent = shop.ask("print_send", json!({ "name": "Gear.gcode" }));
    assert_eq!(shop.over(&sent["id"])["state"], "completed");
    let got = shop.sent().remove(0);
    assert_eq!(got.header("printNow"), Some("false"));
    assert_eq!(mappings(&got), json!([]));
    shop.state.lock().unwrap().detail["status"] = json!("printing");
    let sent = shop.ask("print_send", json!({ "name": "Gear.gcode" }));
    let job = shop.over(&sent["id"]);
    assert_eq!(job["state"], "error");
    assert!(
        job["message"]
            .as_str()
            .unwrap()
            .contains("The printer is busy")
    );
    assert_eq!(shop.sent().len(), 1);
    // A test's own session searches no network.
    assert!(shop.call("print_host_search", json!({})).is_err());
}

#[test]
fn a_creator_5_has_its_page_among_the_others() {
    let shop = Shop::new();
    shop.connected();
    let host = shop.ask("print_host", json!({}));
    assert_eq!(host["native"], true);
    assert_eq!(host["storage"], true);
    assert_eq!(
        (&host["page"], &host["storage_delete"]),
        (&json!(false), &json!(false))
    );
    assert_eq!(shop.ask("device_info", json!({}))["family"], "flashforge");
    assert_eq!(shop.ask("device_online", json!({}))["online"], true);
    let now = shop.ask("device_read", json!({}));
    assert_eq!(now["caps"]["slots"], "ifs");
    assert_eq!(now["reading"]["state"], "idle");
    // Asked first, then sent, then looked at.
    let heat = json!({ "action": "temperature", "heater": "nozzle1", "target": 215 });
    let asked = shop.ask("device_command", heat.clone());
    assert!(
        asked["confirm"]["lines"][0]
            .as_str()
            .unwrap()
            .contains("T2")
    );
    assert!(shop.state.lock().unwrap().told.is_empty());
    let mut sure = heat;
    sure["confirmed"] = json!(true);
    assert_eq!(shop.ask("device_command", sure)["sent"], "temperature");
    assert_eq!(
        shop.ask("device_read", json!({}))["reading"]["heaters"][1]["target"],
        215.0
    );
    // A slot, by the dialog of its own.
    let slot = shop.ask("device_slot", json!({ "unit": 0, "slot": 1 }));
    assert_eq!(
        (&slot["own"], &slot["color"]),
        (&json!(true), &json!("#2E54DD"))
    );
    let holds = json!({ "action": "holds", "unit": 0, "slot": 1, "filament": "ABS", "color": "#1B1B1B", "confirmed": true });
    shop.ask("device_command", holds);
    let now = shop.ask("device_read", json!({}));
    assert_eq!(now["reading"]["slots"][0]["slots"][1]["type"], "ABS");
    // Its files, and one printed again.
    let files = shop.ask("printer_files", json!({}));
    assert_eq!(files["files"][0]["name"], "Gear.gcode.3mf");
    let file = json!({ "name": "Gear.gcode.3mf", "options": { "leveling": true } });
    assert!(shop.call("printer_file_print", file.clone()).is_err());
    let check = shop.ask("printer_file_check", file.clone());
    assert!(check["advice"].as_str().unwrap().contains("T2 → 2: ABS"));
    assert_eq!(shop.ask("printer_file_print", file)["started"], true);
    assert_eq!(
        shop.ask("device_read", json!({}))["reading"]["state"],
        "preparing"
    );
    for said in shop.answers.lock().unwrap().iter() {
        assert!(!said.contains(CODE), "{said}");
    }
}
