use super::*;

fn settings(json: &str) -> Settings {
    Settings::from_json(json).unwrap()
}

#[test]
fn a_text_is_read_entry_by_entry() {
    let (all, problems) =
        parse("0.6: a=1, b = 2 | T2 0.4 High Flow: c=3| hf:d=4 | nonsense | x:e=5 | 0.4: , f");
    let entry = |tool, size, flow, values: &[(&str, &str)]| Entry {
        tool,
        size,
        flow,
        values: (values.iter())
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect(),
    };
    assert_eq!(
        all,
        [
            entry(0, 0.6, None, &[("a", "1"), ("b", "2")]),
            entry(2, 0.4, Some(Mode::HighFlow), &[("c", "3")]),
            entry(0, 0.0, Some(Mode::HighFlow), &[("d", "4")]),
        ]
    );
    assert_eq!(
        problems,
        [
            "\"nonsense\": no \"<nozzle>:\" before the values",
            "\"x\": not a nozzle diameter, flow type or tool",
            "\"f\": not key=value",
        ]
    );
    assert!(parse("T0: a=1").0.is_empty(), "tools are counted from 1");
}

#[test]
fn the_width_that_says_most_of_the_nozzle_is_taken() {
    let table = "0.6: outer_wall_line_width=0.62, line_width=x | T2: outer_wall_line_width=105% \
                 | T2 0.6: outer_wall_line_width=0.7 | 0.6: outer_wall_line_width=0.9";
    let of = |tool, size| width(table, "outer_wall_line_width", tool, size);
    assert_eq!(of(1, 0.4), None);
    assert_eq!(of(1, 0.6).as_deref(), Some("0.62"));
    assert_eq!(of(2, 0.4).as_deref(), Some("105%"));
    assert_eq!(of(2, 0.6).as_deref(), Some("0.7"));
    assert_eq!(width(table, "line_width", 1, 0.6), None, "x is no width");
    assert_eq!(
        width_problems(table, &["outer_wall_line_width", "line_width"]),
        ["line_width: \"x\" is not a line width"]
    );
}

/// A U1 with a 0.6 mm nozzle on its second tool, and three filaments.
fn u1(more: &str) -> Settings {
    settings(&format!(
        r#"{{"nozzle_diameter": ["0.4", "0.6", "0.4", "0.4"],
            "filament_diameter": ["1.75", "1.75", "1.75"],
            "nozzle_temperature": ["210", "211", "212"],
            "filament_flow_ratio": ["1", "0.98", "0.97"],
            "filament_volume_type": ["standard", "standard", "high_flow"], {more}}}"#
    ))
}

#[test]
fn a_filament_has_the_values_of_the_nozzle_it_prints_from() {
    // By size, by tool over size whatever comes first in the text, by flow.
    let mut own = u1(r#""filament_nozzle_variants": [
        "0.6: nozzle_temperature=230",
        "T2: nozzle_temperature=240 | 0.6: nozzle_temperature=230, filament_flow_ratio=0.9",
        "high_flow: filament_flow_ratio=0.8 | standard: nozzle_temperature=1"]"#);
    assert!(go_by_the_nozzle(&own, &[0.4, 0.6, 0.4, 0.4]));
    assert_eq!(of_filaments(&mut own), Vec::<String>::new());
    assert_eq!(
        own.texts("nozzle_temperature").unwrap(),
        ["210", "240", "212"]
    );
    assert_eq!(
        own.texts("filament_flow_ratio").unwrap(),
        ["1", "0.9", "0.8"]
    );
    // Put on another tool, a filament has that one's.
    let mut moved = u1(r#""filament_nozzle_assignment": ["2", "1", "0"],
        "filament_nozzle_variants": ["0.6: nozzle_temperature=230",
            "0.6: nozzle_temperature=240", ""]"#);
    of_filaments(&mut moved);
    assert_eq!(
        moved.texts("nozzle_temperature").unwrap(),
        ["230", "211", "212"]
    );
}

#[test]
fn what_is_no_filaments_value_is_said_and_left_out() {
    for (text, why) in [
        (
            "0.4: wall_loops=3",
            "\"wall_loops\" is not a filament value",
        ),
        (
            "0.4: filament_type=PLA",
            "\"filament_type\" is not a filament value",
        ),
        (
            "0.4: nozzle_temperature=hot",
            "\"hot\" is not a value of nozzle_temperature",
        ),
        (
            "nozzle_temperature=230",
            "\"nozzle_temperature=230\": no \"<nozzle>:\" before the values",
        ),
    ] {
        let mut own = u1(&format!(r#""filament_nozzle_variants": ["{text}"]"#));
        let before = own.clone();
        let said = of_filaments(&mut own);
        let expected = format!("Some per-nozzle filament values were ignored: {why}");
        assert_eq!(said, [expected], "{text}");
        assert_eq!(own, before, "{text}");
    }
    assert!(of_filaments(&mut u1(r#""filament_nozzle_variants": ["", " "]"#)).is_empty());
}

#[test]
fn a_process_split_by_size_is_laid_out_for_each_extruder() {
    let process = r#""print_extruder_id": ["0", "0", "0"],
        "print_extruder_variant": ["Direct Drive Standard", "Direct Drive Standard",
            "Direct Drive High Flow"],
        "outer_wall_speed": ["200", "100", "250"], "wall_loops": "2","#;
    let mut own = u1(&format!(
        r#"{process} "print_extruder_nozzle_diameter": ["0.4", "0.6", "0.4"]"#
    ));
    // Read by size as it is, and the same once it is laid out.
    let read = |own: &Settings, filament: usize| {
        let of = edge_config::variants::process_for(own, filament);
        of.text("outer_wall_speed").unwrap().to_owned()
    };
    assert_eq!([0, 1, 2].map(|at| read(&own, at)), ["200", "100", "250"]);
    by_size(&mut own).unwrap();
    assert_eq!([0, 1, 2].map(|at| read(&own, at)), ["200", "100", "250"]);
    assert_eq!(
        own.texts("print_extruder_id").unwrap(),
        ["1", "1", "2", "2", "3", "3", "4", "4"]
    );
    // The 0.6 has no place of its own for high flow: its only one.
    assert_eq!(
        own.texts("outer_wall_speed").unwrap(),
        ["200", "250", "100", "100", "200", "250", "200", "250"]
    );
    // Without sizes nothing changes, unless the printer asks for it.
    let mut plain = u1(process.trim_end_matches(','));
    let before = plain.clone();
    by_size(&mut plain).unwrap();
    assert_eq!(plain, before);
}

#[test]
fn a_printer_that_asks_for_it_has_its_process_read_by_tool() {
    let mut own = settings(
        r#"{"nozzle_diameter": ["0.4", "0.4"], "filament_diameter": ["1.75", "1.75"],
            "print_extruder_id": ["1", "1", "2", "2"],
            "print_extruder_variant": ["Direct Drive Standard", "Direct Drive High Flow",
                "Direct Drive Standard", "Direct Drive High Flow"],
            "outer_wall_speed": ["200", "250", "120", "150"], "tool_slot_model": "0"}"#,
    );
    let read = |own: &Settings, filament: usize| {
        let of = edge_config::variants::process_for(own, filament);
        of.text("outer_wall_speed").unwrap().to_owned()
    };
    assert_eq!(read(&own, 1), "200", "every nozzle reads the first's");
    own.insert("tool_slot_model", Value::One("1".to_owned()));
    // A list of another length than the layout is read as ever.
    own.insert(
        "inner_wall_speed",
        Value::Many(["90", "80"].map(str::to_owned).to_vec()),
    );
    let inner = |own: &Settings| {
        let of = edge_config::variants::process_for(own, 1);
        of.text("inner_wall_speed").unwrap().to_owned()
    };
    assert_eq!([0, 1].map(|filament| read(&own, filament)), ["200", "120"]);
    assert_eq!(inner(&own), "90");
    by_size(&mut own).unwrap();
    assert_eq!(inner(&own), "90");
    assert_eq!([0, 1].map(|filament| read(&own, filament)), ["200", "120"]);
}

/// A value set for nozzles of a size and flow, and read back for them: the
/// more is said of a nozzle, the later it counts.
#[test]
fn a_filaments_text_is_edited_by_nozzle() {
    let on = |size: f64, high: Option<bool>| ForNozzles {
        size: (size > 0.0).then_some(size),
        high_flow: high,
    };
    let key = "nozzle_temperature";
    let set = |text: &str, nozzles, value| set_filament_value_for(text, nozzles, key, value);
    let text = set("T2: filament_flow_ratio=0.95", on(0.6, None), Some("230"));
    assert_eq!(
        text,
        "T2: filament_flow_ratio=0.95 | 0.6: nozzle_temperature=230"
    );
    let text = set(&text, on(0.6, Some(true)), Some("245"));
    let text = set(&text, on(0.0, Some(true)), Some("240"));
    let read = |nozzles| filament_value_for(&text, nozzles, key);
    assert_eq!(read(on(0.0, None)), None);
    assert_eq!(read(on(0.4, Some(true))).as_deref(), Some("240"));
    assert_eq!(read(on(0.4, Some(false))), None);
    assert_eq!(read(on(0.6, Some(false))).as_deref(), Some("230"));
    assert_eq!(read(on(0.6, Some(true))).as_deref(), Some("245"));
    assert_eq!(filament_value_sizes(&text), [0.6]);
    assert_eq!(
        filament_values_set_for(&text, on(0.6, Some(true))),
        [(key.into(), "245".into())]
    );
    let text = set(&text, on(0.6, Some(true)), None);
    assert_eq!(
        text,
        "T2: filament_flow_ratio=0.95 | 0.6: nozzle_temperature=230 | high_flow: nozzle_temperature=240"
    );
    assert!(goes_by_nozzle(key) && goes_by_nozzle("filament_flow_ratio"));
    assert!(!goes_by_nozzle("hot_plate_temp") && !goes_by_nozzle("filament_density"));
}

/// The table of a filament's values: a line for each value, and the text
/// those lines make (FilamentNozzleValuesDialog.cpp `text`).
#[test]
fn a_filaments_text_is_a_table_and_back() {
    let text = "T2: filament_flow_ratio=0.95 | 0.6 high_flow: nozzle_temperature=245 | x: a=1";
    let (mut lines, problems) = filament_nozzle_values(text);
    assert_eq!(problems.len(), 1);
    let of = |tool, size, high_flow, key: &str, value: &str| NozzleValue {
        tool,
        size,
        high_flow,
        key: key.into(),
        value: value.into(),
    };
    assert_eq!(
        lines,
        [
            of(Some(2), None, None, "filament_flow_ratio", "0.95"),
            of(None, Some(0.6), Some(true), "nozzle_temperature", "245"),
        ]
    );
    // One for the same nozzles joins them; one for none, or with no value,
    // is left out.
    lines.push(of(Some(2), None, None, "nozzle_temperature", "221"));
    lines.push(of(None, None, None, "nozzle_temperature", "222"));
    lines.push(of(Some(1), None, None, "nozzle_temperature", ""));
    assert_eq!(
        filament_nozzle_text(&lines),
        "T2: filament_flow_ratio=0.95, nozzle_temperature=221 | \
         0.6 high_flow: nozzle_temperature=245"
    );
}

#[test]
fn a_value_for_a_nozzle_is_one_of_its_setting() {
    for (key, value, fits) in [
        ("nozzle_temperature", "230", true),
        ("nozzle_temperature", "230.5", false),
        ("filament_flow_ratio", "0.98", true),
        ("filament_flow_ratio", "0,98", false),
        ("filament_z_hop_types", "Spiral Lift", true),
        ("filament_z_hop_types", "Spiral", false),
        ("filament_z_hop", "nil", true),
        ("filament_wipe", "0", true),
        ("filament_wipe", "2", false),
        ("filament_flow_ratio", "nil", false),
        ("enable_pressure_advance", "1", true),
        ("enable_pressure_advance", "yes", false),
        ("filament_type", "PLA", false),
        ("wall_loops", "2", false),
    ] {
        assert_eq!(is_filament_nozzle_value(key, value), fits, "{key}={value}");
    }
    // Texts are one for every nozzle.
    assert!(!goes_by_nozzle("filament_start_gcode"));
    assert!(!goes_by_nozzle("filament_adaptive_flow_table"));
}
