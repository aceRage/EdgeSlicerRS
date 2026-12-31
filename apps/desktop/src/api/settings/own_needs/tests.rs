use super::*;

fn settings(json: &str) -> Settings {
    let mut all = edge_config::reference_defaults().clone();
    all.overlay(&Settings::from_json(json).unwrap());
    all
}

fn filament_edit(json: &str, key: &str, answers: usize) -> Result<Changes, String> {
    let settled = settings(json);
    let edit = Edit {
        key,
        index: 1,
        settled: &settled,
        vendors_start: None,
        start: String::new(),
    };
    filament(edit, &vec![true; answers]).map_err(|question| {
        assert!(question.no.is_none(), "a notice");
        question.text
    })
}

fn printer_edit(json: &str, key: &str, answers: usize) -> Result<Changes, String> {
    let settled = settings(json);
    let edit = Edit {
        key,
        index: 0,
        settled: &settled,
        vendors_start: None,
        start: String::new(),
    };
    printer(edit, &vec![true; answers]).map_err(|question| question.text)
}

fn changed(pairs: &[(&str, &str)]) -> Result<Changes, String> {
    Ok((pairs.iter())
        .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
        .collect())
}

#[test]
fn a_nozzle_temperature_is_held_to_the_filaments_own_range() {
    // The second filament is edited: its range counts, not the first's.
    let json = |set: i32| {
        format!(
            r#"{{"nozzle_temperature": ["220", "{set}"],
                "nozzle_temperature_range_low": ["190", "240"],
                "nozzle_temperature_range_high": ["240", "270"]}}"#
        )
    };
    let key = "nozzle_temperature";
    assert_eq!(filament_edit(&json(240), key, 0), changed(&[]));
    assert_eq!(filament_edit(&json(270), key, 0), changed(&[]));
    for out in [239, 271] {
        let said = filament_edit(&json(out), key, 0).unwrap_err();
        assert!(said.ends_with(
            "The recommended nozzle temperature for this filament type is [240, 270] degrees Celsius."
        ), "{said}");
        // Said once; the value stands.
        assert_eq!(filament_edit(&json(out), key, 1), changed(&[]));
    }
}

#[test]
fn a_range_is_looked_at_itself() {
    let said = |low: i32, high: i32| {
        let json = format!(
            r#"{{"nozzle_temperature_range_low": ["{low}"], "nozzle_temperature_range_high": ["{high}"]}}"#
        );
        filament_edit(&json, "nozzle_temperature_range_low", 0)
    };
    assert_eq!(said(190, 300), changed(&[]));
    assert!(said(180, 220).unwrap_err().contains("less than 190"));
    let both = said(310, 305).unwrap_err();
    assert!(both.contains("greater than 300") && both.contains("cannot be higher"));
}

#[test]
fn a_chamber_waits_for_no_more_than_it_is_heated_to() {
    let json = r#"{"chamber_temperature": ["40"], "chamber_minimal_temperature": ["55"]}"#;
    let key = "chamber_minimal_temperature";
    let said = filament_edit(json, key, 0).unwrap_err();
    assert!(said.contains("(55℃)") && said.contains("(40℃)"), "{said}");
    assert_eq!(filament_edit(json, key, 1), changed(&[(key, "40")]));
    // Too warm for PLA, on a printer that heats its chamber.
    let warm = |heats: &str| {
        format!(
            r#"{{"chamber_temperature": ["60"], "filament_type": ["PLA"],
                "support_chamber_temp_control": "{heats}"}}"#
        )
    };
    let key = "chamber_temperature";
    assert!(
        filament_edit(&warm("1"), key, 0)
            .unwrap_err()
            .ends_with("is 45")
    );
    assert_eq!(filament_edit(&warm("0"), key, 0), changed(&[]));
}

#[test]
fn a_filament_flows_at_least_a_little() {
    let key = "filament_max_volumetric_speed";
    let json = r#"{"filament_max_volumetric_speed": ["12", "0.2"]}"#;
    assert!(filament_edit(json, key, 0).is_err());
    assert_eq!(filament_edit(json, key, 1), changed(&[(key, "0.5")]));
    let json = r#"{"filament_max_volumetric_speed": ["0.2", "0.5"]}"#;
    assert_eq!(filament_edit(json, key, 0), changed(&[]));
}

#[test]
fn a_fan_kept_off_has_no_speed_on_the_first_layer() {
    let json = r#"{"close_fan_the_first_x_layers": ["1", "2"], "initial_layer_fan_speed": ["40"]}"#;
    let key = "close_fan_the_first_x_layers";
    assert_eq!(
        filament_edit(json, key, 0),
        changed(&[("initial_layer_fan_speed", "-1")])
    );
    let json = r#"{"close_fan_the_first_x_layers": ["1", "0"], "initial_layer_fan_speed": ["40"]}"#;
    assert_eq!(filament_edit(json, key, 0), changed(&[]));
}

#[test]
fn a_diameter_and_a_pellet_flow_say_the_same() {
    // The reference's own defaults: 1.75 mm and 0.4157.
    let of = |json: &str, key: &str| filament_edit(json, key, 0).unwrap();
    let flow = of(r#"{"filament_diameter": ["1.75"]}"#, "filament_diameter");
    assert_eq!(flow["pellet_flow_coefficient"], "0.415752");
    let json = r#"{"pellet_flow_coefficient": ["0.415752"], "filament_diameter": ["3"]}"#;
    let diameter = of(json, "pellet_flow_coefficient");
    assert_eq!(diameter["filament_diameter"], "1.75");
}

#[test]
fn a_pressure_model_is_read_line_by_line() {
    assert_eq!(pressure_model(""), Ok(()));
    assert_eq!(
        pressure_model("0.04,3.96,3000\n\n0.033, 10.1 ,3000\r\n"),
        Ok(())
    );
    let wrong = |model: &str| pressure_model(model).unwrap_err();
    assert_eq!(
        wrong("0.04,3.96,3000\n0.03;1,2"),
        "Line 2: only numbers, commas and dots are allowed"
    );
    assert!(wrong("0.04,3.96").contains("exactly 3"));
    assert!(wrong("0.04,,3000").contains("invalid numeric value"));
    assert!(wrong("2,3,4").contains("PA value must be less than 2"));
    assert!(wrong("0.5,0.5,4").contains("flow value"));
    assert!(wrong("0.5,5,5").contains("acceleration value"));
}

#[test]
fn a_printer_of_several_nozzles_has_no_change_by_hand() {
    let key = "single_extruder_multi_material";
    let json = |semm: &str| {
        format!(
            r#"{{"{key}": "{semm}", "manual_filament_change": "1", "purge_in_prime_tower": "1"}}"#
        )
    };
    assert_eq!(
        printer_edit(&json("0"), key, 0),
        changed(&[
            ("manual_filament_change", "0"),
            ("purge_in_prime_tower", "0")
        ])
    );
    assert_eq!(printer_edit(&json("1"), key, 0), changed(&[]));
}

#[test]
fn an_input_shaper_is_one_of_the_firmwares() {
    let json = |flavor: &str, on: &str| {
        format!(
            r#"{{"gcode_flavor": "{flavor}", "input_shaping_emit": "{on}", "input_shaping_type": "ZVDDD"}}"#
        )
    };
    let key = "gcode_flavor";
    assert_eq!(
        printer_edit(&json("reprapfirmware", "1"), key, 0),
        changed(&[])
    );
    assert_eq!(
        printer_edit(&json("marlin2", "1"), key, 0),
        changed(&[("input_shaping_type", "ZV")])
    );
    // None is written, so nothing is put right.
    assert_eq!(printer_edit(&json("marlin2", "0"), key, 0), changed(&[]));
}

#[test]
fn a_type_1_tower_needs_the_flush_in_the_change_gcode() {
    let json = |gcode: &str| {
        format!(r#"{{"wipe_tower_type": "type1", "change_filament_gcode": "{gcode}"}}"#)
    };
    let key = "wipe_tower_type";
    let said = printer_edit(&json("T[next_extruder]"), key, 0).unwrap_err();
    assert!(said.starts_with("Wipe tower type: this printer's Change filament G-code does not use the flush_length placeholder, so Type 1 purges"), "{said}");
    assert_eq!(
        printer_edit(&json("G1 E[flush_length]"), key, 0),
        changed(&[])
    );
}

#[test]
fn a_size_for_one_nozzle_is_offered_to_the_others() {
    let json = |shared: &str, sizes: &str| {
        format!(r#"{{"single_extruder_multi_material": "{shared}", "nozzle_diameter": {sizes}}}"#)
    };
    let mixed = r#"["0.6", "0.4", "0.4"]"#;
    let key = "nozzle_diameter";
    let said = printer_edit(&json("0", mixed), key, 0).unwrap_err();
    assert!(
        said.ends_with("applies to Extruder 1 only.\n\nApply 0.6 mm to every extruder instead?"),
        "{said}"
    );
    let all = changed(&[("nozzle_diameter#1", "0.6"), ("nozzle_diameter#2", "0.6")]);
    assert_eq!(printer_edit(&json("0", mixed), key, 1), all);
    // One nozzle for all: every size, or none of it.
    assert_eq!(printer_edit(&json("1", mixed), key, 1), all);
    let answered = |shared: &str| {
        let settled = settings(&json(shared, mixed));
        let edit = Edit {
            key,
            index: 0,
            settled: &settled,
            vendors_start: None,
            start: String::new(),
        };
        printer(edit, &[false]).map_err(|question| question.text)
    };
    assert_eq!(answered("0"), changed(&[]));
    assert_eq!(answered("1"), changed(&[("nozzle_diameter#0", "0.4")]));
    // Alike already.
    let alike = json("0", r#"["0.6", "0.6"]"#);
    assert_eq!(printer_edit(&alike, key, 0), changed(&[]));
}
