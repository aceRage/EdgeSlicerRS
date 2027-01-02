//! A Creality K3 as the page sends to it, against a mock on 127.0.0.1
//! (`creality_mock`).

use super::*;
use crate::hosts::{
    creality::{TEST_LOCK, TEST_PORT},
    creality_mock::{FOLDER, Mock, State, creality, k2_plus, k3, k3_holders},
};
use std::sync::atomic::Ordering;

const K3: &str = "Creality K3 0.4 nozzle";

struct Shop {
    session: Arc<Session>,
    mock: Mock,
    state: Arc<Mutex<State>>,
    /// The WebSocket's port is every session's.
    _only: std::sync::MutexGuard<'static, ()>,
    _dir: tempfile::TempDir,
}

impl Drop for Shop {
    fn drop(&mut self) {
        TEST_PORT.store(0, Ordering::SeqCst);
    }
}

impl Shop {
    /// A plate of two filaments sliced for a K3, connected to the mock.
    fn new(state: State) -> Self {
        let only = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let (mock, state) = creality(state);
        TEST_PORT.store(mock.socket_port, Ordering::SeqCst);
        let dir = tempfile::tempdir().unwrap();
        let session = Arc::new(Session::with_settings(None, Some(dir.path().to_owned())));
        let id = open(&session, SMALL);
        let presets = ask(
            &session,
            "presets",
            json!({ "vendor": "Creality", "machine": K3 }),
        );
        let filament = (presets["filaments"].as_array().unwrap().iter())
            .find(|name| name.as_str().unwrap().contains("Hyper PLA"))
            .unwrap()
            .clone();
        ask(
            &session,
            "project_set",
            json!({
                "project": id, "source": "presets", "vendor": "Creality",
                "machine": K3, "process": presets["processes"][0],
                "filaments": [filament, filament], "initial": true,
            }),
        );
        let object = ask(&session, "scene", json!({}))["objects"][0].clone();
        ask(
            &session,
            "scene_edit",
            json!({ "project": id, "op": "part_filament", "object": object["id"],
                "parts": [object["part_list"][1]["id"]], "filament": 2 }),
        );
        ask(&session, "slice", json!({}));
        assert_eq!(wait(&session, id)["state"], "done");
        ask(
            &session,
            "print_host_set",
            json!({ "add": true, "name": "Workshop", "host_type": "crealityprint",
                "print_host": mock.http.address() }),
        );
        Self {
            session,
            mock,
            state,
            _only: only,
            _dir: dir,
        }
    }

    fn ask(&self, name: &str, args: Value) -> Value {
        ask(&self.session, name, args)
    }

    fn refused(&self, options: Value) -> String {
        let args = json!({ "name": "Gear.gcode", "start": true, "options": options });
        self.session.call("print_send", &args).unwrap_err()
    }

    fn over(&self, id: &Value) -> Value {
        for _ in 0..800 {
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

    /// The `set` messages the printer got.
    fn told(&self) -> Vec<Value> {
        let told = self.state.lock().unwrap().told.clone();
        (told.into_iter().filter(|one| one["method"] == "set")).collect()
    }
}

#[test]
fn a_plate_goes_to_a_k3_with_the_slots_chosen() {
    let shop = Shop::new(k3());
    let host = shop.ask("print_host", json!({}));
    assert_eq!(host["connection"]["host_type"], "crealityprint");
    assert_eq!(host["offers"]["creality"], true);
    assert_eq!(
        (&host["can_send"], &host["can_start"]),
        (&json!(true), &json!(true))
    );
    let tested = shop.ask("print_host_test", json!({}));
    assert_eq!(tested["ok"], true, "{tested}");

    let offered = shop.ask("printer_toolheads", json!({}));
    assert_eq!(offered["problem"], Value::Null, "{offered}");
    assert_eq!(offered["question"], Value::Null, "{offered}");
    assert_eq!(offered["creality"]["cfs"], true);
    assert_eq!(offered["toolheads"][1]["name"], "CFS Nano 1B");
    assert!(
        offered["creality"]["note"]
            .as_str()
            .unwrap()
            .contains("Nozzle 4: 0.4 mm")
    );
    let mut first = [&offered["mapping"][0], &offered["mapping"][1]].map(|at| at.as_i64().unwrap());
    first.sort_unstable();
    assert_eq!(first, [0, 1]);

    // No slot is refused, an empty one asked about.
    assert!(
        shop.refused(json!({ "mapping": [0, -1] }))
            .contains("has no CFS slot")
    );
    assert!(
        shop.refused(json!({ "mapping": [0, 3] }))
            .contains("as empty")
    );
    assert!(shop.mock.http.asked().iter().all(|one| one == "GET /info"));
    let sent = shop.ask(
        "print_send",
        json!({ "name": "Small gear.gcode", "start": true,
            "options": { "mapping": [1, 0], "self_test": true } }),
    );
    let job = shop.over(&sent["id"]);
    assert_eq!(job["state"], "completed", "{job}");
    let told = shop.told();
    let path = format!("{FOLDER}/Small_gear.gcode");
    assert_eq!(told.len(), 2);
    let list = &told[0]["params"]["colorMatch"];
    assert_eq!(list["path"], path);
    for (at, id, slot) in [(0, "T1A", 1), (1, "T1B", 0)] {
        assert_eq!(list["list"][at]["id"], id);
        assert_eq!(list["list"][at]["boxId"], 1);
        assert_eq!(list["list"][at]["materialId"], slot);
        assert_eq!(list["list"][at]["type"], "PLA");
    }
    assert_eq!(
        told[1]["params"]["multiColorPrint"],
        json!({ "gcode": path, "enableSelfTest": 1 })
    );
    // The bytes are those of the plate.
    let (_, _, file) = shop.mock.http.got().last().unwrap().form().remove(0);
    assert!(String::from_utf8_lossy(&file).contains("T1"));
    let history = shop.ask("print_history", json!({})).to_string();
    assert!(history.contains("CrealityPrint") && history.contains("Workshop"));
    // It prints now: the next one waits.
    let offered = shop.ask("printer_toolheads", json!({}));
    assert_eq!(offered["state"], "printing");
    // Its model is not the preset's.
    shop.state.lock().unwrap().info["model"] = json!("F008");
    let warned = shop.ask("printer_toolheads", json!({}))["warnings"].to_string();
    assert!(warned.contains("reports itself as a K2 Plus"), "{warned}");
    // A test's own session searches no network.
    let search = json!({ "host_type": "crealityprint" });
    assert!(shop.session.call("print_host_search", &search).is_err());
}

#[test]
fn an_upload_or_holders_send_no_mapping() {
    let shop = Shop::new(k3_holders());
    let sent = shop.ask("print_send", json!({ "name": "Gear.gcode" }));
    assert_eq!(shop.over(&sent["id"])["state"], "completed");
    assert!(shop.told().is_empty());
    let offered = shop.ask("printer_toolheads", json!({}));
    assert_eq!(offered["creality"]["holders"], true);
    assert_eq!(offered["mapping"], json!([0, 1]));
    let sent = shop.ask("print_send", json!({ "name": "Gear.gcode", "start": true }));
    let job = shop.over(&sent["id"]);
    assert_eq!(job["state"], "completed", "{job}");
    assert_eq!(
        shop.told(),
        [json!({ "method": "set", "params": {
            "opGcodeFile": format!("printprt:{FOLDER}/Gear.gcode"), "enableSelfTest": 0,
        } })]
    );
}

#[test]
fn a_project_takes_the_filaments_of_a_cfs() {
    let shop = Shop::new(k2_plus());
    let told = shop.ask("filament_sync", json!({}));
    let heads = told["toolheads"].as_array().unwrap();
    // Without the spool holder beside it.
    assert_eq!(heads.len(), 4, "{told}");
    assert_eq!(heads[0]["index"], 0);
    assert_eq!(heads[0]["colour"], "#FF1E1E");
    assert!(
        heads[0]["preset"].as_str().unwrap().contains("Hyper PLA"),
        "{told}"
    );
    assert_eq!(heads[0]["name"], "Hyper PLA");
    for (at, own) in [(1, "Generic PLA @"), (2, "Generic PETG @")] {
        assert!(
            heads[at]["preset"].as_str().unwrap().starts_with(own),
            "{told}"
        );
    }
    assert_eq!(heads[3]["empty"], true);
    *shop.state.lock().unwrap() = k3_holders();
    shop.state.lock().unwrap().info["model"] = json!("F008");
    let none = shop.ask("filament_sync", json!({}));
    assert!(
        none["problem"]
            .as_str()
            .unwrap()
            .contains("no CFS attached")
    );
}

#[test]
fn a_k3_has_its_page_among_the_others() {
    let shop = Shop::new(k3());
    let host = shop.ask("print_host", json!({}));
    for (key, is) in [
        ("native", true),
        ("storage", true),
        ("page", true),
        ("storage_delete", false),
    ] {
        assert_eq!(host[key], is, "{key}");
    }
    assert!(host["storage_reason"].is_null());
    assert_eq!(shop.ask("device_info", json!({}))["family"], "creality");
    assert_eq!(shop.ask("device_online", json!({}))["online"], true);
    let now = shop.ask("device_read", json!({}));
    assert_eq!(
        (&now["caps"]["slots"], &now["caps"]["home_only"]),
        (&json!("cfs"), &json!(true))
    );
    assert_eq!(now["reading"]["state"], "idle");
    // Heat is asked first, then sent, then looked at; the lamp is not asked.
    let mut heat = json!({ "action": "temperature", "heater": "bed", "target": 60 });
    let asked = shop.ask("device_command", heat.clone());
    assert!(
        asked["confirm"]["lines"][0]
            .as_str()
            .unwrap()
            .contains("Bed")
    );
    assert!(shop.told().is_empty());
    heat["confirmed"] = json!(true);
    assert_eq!(shop.ask("device_command", heat)["sent"], "temperature");
    shop.ask("device_command", json!({ "action": "light", "on": false }));
    assert_eq!(shop.told().len(), 2);
    let now = shop.ask("device_read", json!({}));
    assert_eq!(now["reading"]["light"], false);
    // Its files, and one printed again once that was asked.
    let files = shop.ask("printer_files", json!({}));
    assert_eq!(files["files"][0]["name"], "Old bracket.gcode");
    let file = json!({ "name": "Old bracket.gcode", "options": {} });
    assert!(shop.session.call("printer_file_print", &file).is_err());
    let check = shop.ask("printer_file_check", file.clone());
    assert!(check["advice"].as_str().unwrap().contains("CFS slots"));
    assert_eq!(shop.ask("printer_file_print", file)["started"], true);
    let now = shop.ask("device_read", json!({}));
    assert_eq!(now["reading"]["state"], "printing");
    // And no axis is moved.
    let jog = json!({ "action": "jog", "axis": "x", "mm": 10, "confirmed": true });
    assert!(shop.session.call("device_command", &jog).is_err());
}
