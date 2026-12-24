use super::*;

fn curve(args: Value) -> Value {
    flow_curve(&args).unwrap()
}

fn rows(answer: &Value) -> Vec<Row> {
    serde_json::from_value(answer["rows"].clone()).unwrap()
}

#[test]
fn a_table_is_shown_with_the_speed_its_flow_gives() {
    let settled = Settings::from_json(
        r#"{"nozzle_diameter": ["0.4"], "outer_wall_line_width": "105%", "layer_height": "0.2",
            "filament_flow_ratio": ["1", "0.95"], "filament_max_volumetric_speed": ["12", "21"]}"#,
    )
    .unwrap();
    let beside = Beside::of(&settled, 1);
    assert_eq!((beside.width, beside.ratio), (0.42, 0.95));
    assert_eq!(beside.without.to_string(), "0.2=21");
    let none = FlowTable::default();
    let after = |table: &FlowTable, args: Value| beside.edited(table, &args).unwrap().to_string();
    let cell = |column: &str, value: &str| json!({ "edit": { "row": 0, "column": column, "value": value } });
    // The flow, or the speed it is: 100 mm/s of 0.42 x 0.2 mm at 0.95.
    assert_eq!(after(&none, cell("flow", "18,5")), "0.2=18.5");
    assert_eq!(after(&none, cell("speed", "100")), "0.2=7.1645");
    assert_eq!(after(&none, cell("height", "0.1")), "0.1=21");
    // What makes no table changes nothing, and so does the same value.
    for value in ["x", "", "-1", "0", "21"] {
        assert_eq!(after(&none, cell("flow", value)), "", "{value}");
    }
    let two = FlowTable::read("0.1=10 0.2=18");
    assert_eq!(after(&two, cell("height", "0.2")), "0.1=10 0.2=18");
    assert_eq!(after(&two, json!({ "add": true })), "0.1=10 0.2=18 0.3=18");
    assert_eq!(after(&two, json!({ "remove": 0 })), "0.2=18");
    // The last row taken away leaves no table; the one shown without a
    // table cannot be.
    assert_eq!(
        after(&FlowTable::read("0.1=10"), json!({ "remove": 0 })),
        ""
    );
    assert_eq!(after(&none, json!({ "remove": 0 })), "");
    assert_eq!(after(&none, json!({ "add": true })), "0.2=21 0.24=21");
    assert!(beside.edited(&two, &json!({ "remove": 2 })).is_err());
}

#[test]
fn a_curve_says_what_is_wrong_and_where() {
    let stock = curve(json!({ "value": "", "reset": true }));
    assert_eq!(rows(&stock).len(), 10);
    assert_eq!(stock["error"], Value::Null);
    // As it is laid: 16 steps between each two points.
    assert_eq!(stock["line"].as_array().unwrap().len(), 9 * 16 + 1);
    for (value, wrong, row) in [
        (
            "0,0\n1,x\n2,1",
            "Table row 2: Enter a finite number in each cell.",
            json!(1),
        ),
        (
            "0,1",
            "The model must contain at least two points.",
            Value::Null,
        ),
        (
            "1,0\n2,1",
            "Table row 1: The first extrusion length must be 0.",
            json!(0),
        ),
        (
            "0,0\n2,0.5\n2,1",
            "Table row 3: Extrusion lengths must strictly increase.",
            json!(2),
        ),
        (
            "0,0\n2,0\n3,1",
            "Table row 2: Flow correction factors must strictly increase.",
            json!(1),
        ),
        (
            "0,0\n2,0.9",
            "Table row 2: The last flow correction factor must be 1.",
            json!(1),
        ),
    ] {
        let answer = curve(json!({ "value": value }));
        assert_eq!(
            (answer["error"].as_str().unwrap(), &answer["error_row"]),
            (wrong, &row)
        );
        assert_eq!(answer["line"], json!([]));
    }
    // As a preset writes it, the line break in letters.
    let kept = curve(json!({ "value": "0,0\n\\n10,1" }));
    assert_eq!(kept["value"], "0,0\n10,1");
    let none = curve(json!({ "value": "" }));
    assert_eq!(
        (&none["error"], none["value"].as_str()),
        (&Value::Null, Some(""))
    );
    assert!(none["note"].is_string());
}

#[test]
fn a_point_is_moved_between_its_neighbours_and_added_half_way() {
    let value = "0,0\n2,0.5\n4,0.8\n10,1";
    let moved = |row: u32, x: f64, y: f64| {
        curve(json!({ "value": value, "move": { "row": row, "x": x, "y": y } }))
    };
    assert_eq!(
        moved(1, 3.123_456, 0.612_34)["value"],
        "0,0\n3.1235,0.6123\n4,0.8\n10,1"
    );
    assert_eq!(
        moved(1, 9.0, -3.0)["value"],
        "0,0\n3.9999,0.0001\n4,0.8\n10,1"
    );
    // The ends keep their length and their share.
    assert_eq!(moved(0, 1.0, 0.2)["value"], "0,0.2\n2,0.5\n4,0.8\n10,1");
    assert_eq!(moved(3, 12.0, 0.5)["value"], "0,0\n2,0.5\n4,0.8\n12,1");
    let added = curve(json!({ "value": value, "add": 1 }));
    assert_eq!(
        (added["value"].as_str(), &added["row"]),
        (Some("0,0\n2,0.5\n3,0.65\n4,0.8\n10,1"), &json!(2))
    );
    // After the last there is no gap: the one before it is taken.
    assert_eq!(curve(json!({ "value": value, "add": 3 }))["row"], 3);
    // No room between the first two: the next gap.
    let tight = curve(json!({ "value": "0,0\n0.0001,0.5\n10,1", "add": 0 }));
    assert_eq!(tight["row"], 2);
    assert_eq!(
        curve(json!({ "value": "", "add": 0 }))["value"],
        "0,0\n10,1"
    );
    assert_eq!(
        curve(json!({ "value": "0,0.3", "add": 0 }))["value"],
        "0,0.3\n10,1"
    );
    assert_eq!(
        curve(json!({ "value": "5,1", "add": 0 }))["value"],
        "0,0\n5,1"
    );
}

#[test]
fn points_come_from_csv_and_go_to_it() {
    let read = |text: &str| {
        flow_curve(&json!({ "value": "", "csv": text })).map(|answer| answer["value"].clone())
    };
    let two = json!("0,0\n10,1");
    for text in [
        "extrusion_length,flow_correction_factor\n0,0\n10,1\n",
        "\u{feff}x;y\r\n0;0\r\n10;1\r\n",
        "\"0\", \"0\"\n\n10 ,1",
        "0,0;10,1",
        "0,0;\n10,1;",
    ] {
        assert_eq!(read(text), Ok(two.clone()), "{text}");
    }
    assert_eq!(read("0;0,5\n1,5;1"), Ok(json!("0,0.5\n1.5,1")));
    for (text, wrong) in [
        ("", "The CSV file contains no points."),
        (
            "0,0,0\n1,1",
            "CSV line 1: CSV must contain exactly two columns per line.",
        ),
        (
            "x,y\n0,0\n\n2,0.5",
            "CSV line 4: The last flow correction factor must be 1.",
        ),
    ] {
        assert_eq!(read(text), Err(wrong.to_owned()));
    }
    let file = std::env::temp_dir().join(format!("edge-curve-{}.csv", std::process::id()));
    let path = file.to_str().unwrap();
    curve(json!({ "value": "0,0\n10,1", "save": path }));
    let text = std::fs::read_to_string(&file).unwrap();
    let back = curve(json!({ "value": "", "load": path }));
    let refused = flow_curve(&json!({ "value": "0,0", "save": path }));
    std::fs::remove_file(&file).unwrap();
    assert_eq!(text, "extrusion_length,flow_correction_factor\n0,0\n10,1\n");
    assert_eq!(back["value"], two);
    assert!(refused.is_err());
}
