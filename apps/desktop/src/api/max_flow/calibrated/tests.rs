use super::super::tests::{ask, filament, kept, refused, session};
use super::*;

#[test]
fn a_flow_rate_block_makes_the_filaments_flow_ratio() {
    let dir = tempfile::tempdir().unwrap();
    let session = session(dir.path());
    let (stock, _) = filament(&session);
    let first = ask(&session, "calibrated", json!({ "test": "flow_pass1" }));
    assert_eq!(first["filament"], stock.as_str());
    assert_eq!(
        first["blocks"],
        json!([-20.0, -15.0, -10.0, -5.0, 0.0, 5.0, 10.0, 15.0, 20.0])
    );
    assert_eq!(
        (&first["ok"], &first["stock"]),
        (&json!(false), &json!(true))
    );
    let from: f64 = first["from"].as_str().unwrap().parse().unwrap();
    assert_eq!(first["now"], first["from"]);

    // No block chosen, one the test has not, and no name.
    let mut save = json!({ "test": "flow_pass1", "filament": stock, "name": "Mine" });
    let none = "Please choose a block with smoothest top surface.";
    assert_eq!(refused(&session, "calibrated_save", save.clone()), none);
    save["block"] = json!(-7);
    assert_eq!(refused(&session, "calibrated_save", save.clone()), none);
    save["block"] = json!(-5);
    save["name"] = json!(" ");
    assert_eq!(
        refused(&session, "calibrated_save", save.clone()),
        "Please enter the name of the preset you want to save."
    );

    // Pass 1: from * (100 + block) / 100, into a preset of the person's
    // over the stock one, which the project goes on with.
    let name = first["name"].as_str().unwrap().to_owned();
    assert!(name.contains(" Flow Rate Calibrated"), "{name}");
    save["name"] = json!(name);
    let coarse = What::text(from * 0.95);
    let said = ask(&session, "calibrated", save.clone());
    assert_eq!(said["value"], coarse.as_str());
    let saved = ask(&session, "calibrated_save", save);
    assert_eq!(
        (&saved["filament"], &saved["undo"]),
        (&json!(name), &json!(false))
    );
    assert_eq!(kept(dir.path(), &name, RATIO)[0], coarse.as_str());
    assert_eq!(kept(dir.path(), &name, "inherits"), stock.as_str());
    assert_eq!(filament(&session).0, name);

    // Pass 2 starts from there, and writes the same preset.
    let fine = json!({ "test": "flow_pass2", "filament": name, "block": -2 });
    let said = ask(&session, "calibrated", fine.clone());
    assert_eq!(
        (&said["from"], &said["stock"]),
        (&json!(coarse), &json!(false))
    );
    let saved = ask(&session, "calibrated_save", fine);
    let value = What::text(coarse.parse::<f64>().unwrap() * 0.98);
    assert_eq!(
        saved["text"],
        format!("Flow rate calibration result has been saved to preset. {name}: {value}")
    );
    assert_eq!(kept(dir.path(), &name, RATIO)[0], value.as_str());
    // And is taken back.
    assert_eq!(saved["undo"], true);
    ask(&session, "max_flow_undo", json!({}));
    assert_eq!(kept(dir.path(), &name, RATIO)[0], coarse.as_str());

    // A YOLO tile's step is of the flow ratio itself; the ratio printed
    // with can be said.
    let yolo = json!({ "test": "flow_yolo", "filament": name, "from": 0.95, "block": 0.03 });
    assert_eq!(ask(&session, "calibrated", yolo)["value"], "0.98");
    // Nothing that is no flow ratio.
    let far = json!({ "test": "flow_pass1", "filament": name, "from": 1.9, "block": 20 });
    assert_eq!(ask(&session, "calibrated", far)["ok"], false);
}

#[test]
fn a_pressure_advance_is_saved_and_switched_on() {
    let dir = tempfile::tempdir().unwrap();
    let session = session(dir.path());
    let (stock, _) = filament(&session);
    let mut save = json!({ "test": "pressure_advance", "filament": stock, "value": 1.2 });
    save["name"] = json!("Mine");
    assert_eq!(
        refused(&session, "calibrated_save", save.clone()),
        "Please input a valid value (K in 0.0~1.0)"
    );
    save["value"] = json!(0.034);
    ask(&session, "calibrated_save", save.clone());
    assert_eq!(kept(dir.path(), "Mine", ADVANCE)[0], "0.034");
    let on = ask(
        &session,
        "calibrated",
        json!({ "test": "pressure_advance", "filament": "Mine" }),
    );
    assert_eq!(on["now"], "0.034");

    // What the project has set over it would hide the result.
    ask(
        &session,
        "settings_set",
        json!({ "kind": "filament", "filament": 1, "key": ADVANCE, "value": "0.05" }),
    );
    assert_eq!(filament(&session).1[ADVANCE], "0.05");
    save["filament"] = json!("Mine");
    save["value"] = json!(0.041);
    ask(&session, "calibrated_save", save);
    assert_eq!(kept(dir.path(), "Mine", ADVANCE)[0], "0.041");
    assert_eq!(filament(&session).1[ADVANCE], "0.041");
    ask(&session, "max_flow_undo", json!({}));
    assert_eq!(filament(&session).1[ADVANCE], "0.05");
}

/// Each nozzle flow has its own value, and only the one printed at changes.
#[test]
fn a_result_is_of_the_flow_it_was_printed_at() {
    let two = |ratio: Value| {
        let mut own = Settings::default();
        let texts = |value: Value| {
            let all: Vec<String> = serde_json::from_value(value).unwrap();
            edge_config::Value::Many(all)
        };
        own.insert(
            "filament_flow_support",
            texts(json!(["standard", "high_flow"])),
        );
        own.insert(RATIO, texts(ratio));
        own
    };
    for (before, after) in [
        (json!(["0.98", "0.95"]), ["0.98", "0.9"]),
        // One value was that of both.
        (json!(["0.98"]), ["0.98", "0.9"]),
    ] {
        let mut own = two(before);
        put(&mut own, Flow::HighFlow, RATIO, "0.9");
        assert_eq!(own.texts(RATIO).unwrap(), after);
        assert_eq!(entry(&own, RATIO, Flow::Standard).unwrap(), "0.98");
    }
}

/// The blocks to choose from are the numbers on the tiles of the files.
#[test]
fn the_blocks_are_the_tests_tiles() {
    use edge_engine::Model;
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../reference/EdgeSlicer/resources/calib/filament_flow");
    for (test, file) in [
        (FlowTest::Pass1, "flowrate-test-pass1.3mf"),
        (FlowTest::Pass2, "flowrate-test-pass2.3mf"),
        (FlowTest::Yolo, "Orca-LinearFlow.3mf"),
        (FlowTest::YoloPerfectionist, "Orca-LinearFlow_fine.3mf"),
    ] {
        let model = Model::open(&dir.join(file)).unwrap();
        let mut tiles: Vec<f64> = (model.objects().iter())
            .map(|own| own.name()["flowrate_".len()..].replace('m', "-"))
            .map(|own| own.trim_end_matches(".stl").parse().unwrap())
            .collect();
        tiles.sort_by(f64::total_cmp);
        assert_eq!(tiles, test.blocks(), "{file}");
    }
}
