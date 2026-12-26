use super::*;

fn settings(json: &str) -> Settings {
    Settings::from_json(json).unwrap()
}

fn texts(settings: &Settings, key: &str) -> Vec<String> {
    settings.texts(key).unwrap().to_vec()
}

/// Two U1 presets as the Snapmaker profiles have them: a value for the
/// standard nozzle and one for the high-flow nozzle.
fn pla_and_petg() -> (Settings, Settings) {
    let pla = settings(
        r#"{"filament_flow_support": ["standard", "high_flow"],
            "nozzle_temperature": ["215", "220"], "filament_flow_ratio": ["1", "0.99"],
            "filament_retraction_length": ["nil", "1"], "fan_max_speed": ["100", "90"],
            "filament_type": ["PLA"], "filament_ramming_travel_time": ["0", "7"],
            "compatible_printers": ["U1", "U1 0.6"], "filament_vendor": ["Snapmaker"],
            "filament_flow_step_size": ["2"], "compatible_printers_condition": ""}"#,
    );
    let petg = settings(
        r#"{"filament_flow_support": ["standard", "high_flow"],
            "nozzle_temperature": ["255", "260"], "filament_flow_ratio": ["0.95", "1.01"],
            "filament_retraction_length": ["0.6", "nil"], "fan_max_speed": ["40"],
            "filament_type": ["PETG-CF"], "filament_ramming_travel_time": ["3", "8"],
            "chamber_temperature": ["40"]}"#,
    );
    (pla, petg)
}

#[test]
fn each_filament_reads_its_own_presets_standard_values() {
    let (pla, petg) = pla_and_petg();
    let (flat, notes) = for_filaments(&[("PLA", &pla), ("PETG", &petg)], 2, &[]);
    assert!(notes.is_empty());
    assert_eq!(texts(&flat, "nozzle_temperature"), ["215", "255"]);
    assert_eq!(texts(&flat, "filament_flow_ratio"), ["1", "0.95"]);
    assert_eq!(texts(&flat, "filament_retraction_length"), ["nil", "0.6"]);
    assert_eq!(texts(&flat, "fan_max_speed"), ["100", "40"]);
    assert_eq!(texts(&flat, "filament_type"), ["PLA", "PETG-CF"]);
    // Not a flow-variant setting: the first entry, whatever follows it.
    assert_eq!(texts(&flat, "filament_ramming_travel_time"), ["0", "3"]);
    assert_eq!(
        texts(&flat, "filament_flow_support"),
        ["standard", "standard"]
    );
    // What only the second has: the first takes the reference's default.
    assert_eq!(texts(&flat, "chamber_temperature"), ["0", "40"]);
    // Lists naming what a preset suits stay the first's; a single value too.
    assert_eq!(texts(&flat, "compatible_printers"), ["U1", "U1 0.6"]);
    assert_eq!(flat.text("compatible_printers_condition"), Some(""));
    assert!(flat.get("filament_flow_step_size").is_none());
}

#[test]
fn a_filament_at_high_flow_reads_its_high_flow_values() {
    let (pla, petg) = pla_and_petg();
    let flows = [Flow::Standard, Flow::HighFlow];
    let (flat, notes) = for_filaments(&[("PLA", &pla), ("PETG", &petg)], 2, &flows);
    assert!(notes.is_empty());
    assert_eq!(texts(&flat, "nozzle_temperature"), ["215", "260"]);
    assert_eq!(texts(&flat, "filament_flow_ratio"), ["1", "1.01"]);
    // A nil at high flow over a value at standard reads the standard value;
    // a list with no high-flow entry reads its only one.
    assert_eq!(texts(&flat, "filament_retraction_length"), ["nil", "0.6"]);
    assert_eq!(texts(&flat, "fan_max_speed"), ["100", "40"]);
    assert_eq!(
        texts(&flat, "filament_flow_support"),
        ["standard", "high_flow"]
    );
    // At high flow the first filament's nil reads nil only where its first
    // entry is nil too: here its standard entry is nil, its high-flow 1.
    let (flat, _) = for_filaments(&[("PLA", &pla)], 1, &[Flow::HighFlow]);
    assert_eq!(texts(&flat, "filament_retraction_length"), ["1"]);
    assert_eq!(texts(&flat, "nozzle_temperature"), ["220"]);
}

#[test]
fn filaments_past_the_presets_named_take_the_last() {
    let (pla, petg) = pla_and_petg();
    let (flat, _) = for_filaments(&[("PLA", &pla), ("PETG", &petg)], 4, &[]);
    assert_eq!(
        texts(&flat, "nozzle_temperature"),
        ["215", "255", "255", "255"]
    );
    // One preset for three filaments: the same value three times, never
    // its high-flow value for the second.
    let (flat, _) = for_filaments(&[("PLA", &pla)], 3, &[]);
    assert_eq!(texts(&flat, "nozzle_temperature"), ["215", "215", "215"]);
    assert_eq!(texts(&flat, "filament_flow_ratio"), ["1", "1", "1"]);
}

#[test]
fn high_flow_for_a_preset_without_it_is_said_and_reads_standard() {
    let plain = settings(r#"{"nozzle_temperature": ["210"], "filament_type": ["PLA"]}"#);
    let (flat, notes) = for_filaments(&[("Plain PLA", &plain)], 2, &[Flow::HighFlow]);
    assert_eq!(texts(&flat, "nozzle_temperature"), ["210", "210"]);
    assert_eq!(notes.len(), 1);
    assert!(notes[0].contains("filament 1") && notes[0].contains("\"Plain PLA\""));
}

#[test]
fn a_bambu_preset_names_its_variants_by_extruder_variant() {
    // Bambu PLA Basic @BBL H2D: no filament_flow_support of its own.
    let bambu = settings(
        r#"{"filament_extruder_variant": ["Direct Drive Standard", "Direct Drive High Flow", "Direct Drive E3D High Flow"],
            "filament_max_volumetric_speed": ["25", "40", "25"],
            "filament_retraction_length": ["0.4", "0.4", "1"],
            "nozzle_temperature": ["220", "225", "230"]}"#,
    );
    let (flat, notes) = for_filaments(&[("Bambu", &bambu)], 2, &[Flow::Standard, Flow::HighFlow]);
    assert!(notes.is_empty());
    assert_eq!(texts(&flat, "filament_max_volumetric_speed"), ["25", "40"]);
    assert_eq!(texts(&flat, "nozzle_temperature"), ["220", "225"]);
    assert_eq!(
        texts(&flat, "filament_extruder_variant"),
        ["Direct Drive Standard", "Direct Drive Standard"]
    );
    // A TPU high-flow nozzle is a variant of its own, not high flow.
    let tpu = settings(
        r#"{"filament_extruder_variant": ["Direct Drive Standard", "Direct Drive TPU High Flow"],
            "filament_max_volumetric_speed": ["12", "20"]}"#,
    );
    let (flat, notes) = for_filaments(&[("TPU", &tpu)], 1, &[Flow::HighFlow]);
    assert_eq!(texts(&flat, "filament_max_volumetric_speed"), ["12"]);
    assert_eq!(notes.len(), 1);
}

#[test]
fn flows_are_read_by_name_and_anything_else_is_refused() {
    let list = |texts: &[&str]| {
        texts
            .iter()
            .map(|text| text.to_string())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        Flow::list(&list(&["standard", "high_flow"])).unwrap(),
        [Flow::Standard, Flow::HighFlow]
    );
    assert!(Flow::list(&list(&["High Flow"])).is_err());
}

#[test]
fn a_project_packed_per_flow_variant_is_unpacked_by_filament() {
    // As the reference's application saves two U1 filaments of two
    // variants each.
    let mut project = settings(
        r#"{"filament_flow_step_size": ["2", "1", "2"],
            "filament_flow_support": ["standard", "high_flow", "standard", "standard", "high_flow"],
            "nozzle_temperature": ["215", "220", "200", "255", "260"],
            "filament_type": ["PLA", "PLA", "PETG"]}"#,
    );
    unpack_flow_variants(
        &mut project,
        &[Flow::HighFlow, Flow::HighFlow, Flow::Standard],
    );
    assert_eq!(texts(&project, "nozzle_temperature"), ["220", "200", "255"]);
    assert_eq!(
        texts(&project, "filament_flow_support"),
        ["high_flow", "standard", "standard"]
    );
    assert_eq!(texts(&project, "filament_type"), ["PLA", "PLA", "PETG"]);
    assert!(project.get("filament_flow_step_size").is_none());
    // One entry per filament already: left exactly as it is.
    let flat = settings(
        r#"{"filament_flow_step_size": ["1", "1"], "nozzle_temperature": ["215", "255"]}"#,
    );
    let mut same = flat.clone();
    unpack_flow_variants(&mut same, &[Flow::HighFlow]);
    assert_eq!(same, flat);
}

/// Bambu Studio's layout: each filament's values for the kinds of nozzle
/// its preset knows, three for the first filament here and two for the
/// second.
#[test]
fn a_bambu_projects_filaments_read_the_entry_of_their_nozzles_kind() {
    let packed = settings(
        r#"{"filament_self_index": ["1", "1", "1", "2", "2"],
            "filament_extruder_variant": ["Direct Drive Standard", "Direct Drive High Flow",
                "Direct Drive E3D High Flow", "Direct Drive Standard", "Direct Drive High Flow"],
            "filament_max_volumetric_speed": ["21", "40", "22", "12", "nil"],
            "nozzle_temperature": ["220", "230", "225", "255", "260"],
            "filament_type": ["PLA", "PETG"], "filament_colour": ["red", "green"],
            "flush_volumes_vector": ["1", "2", "3", "4", "5"]}"#,
    );
    let read = |flows: &[Flow]| {
        let mut project = packed.clone();
        unpack_nozzle_variants(&mut project, flows);
        project
    };
    let high = read(&[Flow::HighFlow, Flow::HighFlow]);
    assert_eq!(texts(&high, "nozzle_temperature"), ["230", "260"]);
    // Nothing said for a flow is as at the first.
    assert_eq!(texts(&high, "filament_max_volumetric_speed"), ["40", "12"]);
    assert_eq!(texts(&high, "filament_self_index"), ["1", "2"]);
    assert_eq!(
        texts(&high, "filament_extruder_variant"),
        ["Direct Drive High Flow", "Direct Drive High Flow"]
    );
    // One per filament already, and what is no filament's: as they are.
    assert_eq!(texts(&high, "filament_type"), ["PLA", "PETG"]);
    assert_eq!(texts(&high, "flush_volumes_vector").len(), 5);
    let mixed = read(&[Flow::Standard, Flow::HighFlow]);
    assert_eq!(texts(&mixed, "nozzle_temperature"), ["220", "260"]);
    // And again changes nothing.
    let mut again = mixed.clone();
    unpack_nozzle_variants(&mut again, &[Flow::Standard, Flow::HighFlow]);
    assert_eq!(again, mixed);
    // The reference's own projects say 1 for every entry.
    let own = settings(
        r#"{"filament_self_index": ["1", "1"], "filament_colour": ["red", "green"],
            "filament_extruder_variant": ["Direct Drive Standard", "Direct Drive Standard"],
            "nozzle_temperature": ["220", "255"]}"#,
    );
    let mut same = own.clone();
    unpack_nozzle_variants(&mut same, &[Flow::HighFlow, Flow::HighFlow]);
    assert_eq!(same, own);
}

/// Bambu's H2D as its preset has it: seven (extruder, variant) slots.
fn two_extruders_by_variant(volumes: &str) -> Settings {
    settings(&format!(
        r#"{{"single_extruder_multi_material": "0", "nozzle_diameter": ["0.4", "0.4"],
            "extruder_type": ["Direct Drive", "Direct Drive"], {volumes}
            "printer_extruder_id": ["1", "1", "1", "2", "2", "2", "2"],
            "printer_extruder_variant": ["Direct Drive Standard", "Direct Drive High Flow", "Direct Drive E3D High Flow",
                "Direct Drive Standard", "Direct Drive High Flow", "Direct Drive TPU High Flow", "Direct Drive E3D High Flow"],
            "retraction_length": ["0.8", "0.9", "1.0", "0.6", "0.7", "1.2", "1.1"],
            "z_hop": ["0.4", "0.4", "0.4", "0.2", "0.2", "0.2", "0.2"],
            "nozzle_volume": ["130", "133", "133", "145", "148", "148", "148"]}}"#
    ))
}

#[test]
fn each_extruder_reads_its_own_nozzles_slot() {
    let mut printer = two_extruders_by_variant("");
    assert!(for_extruders(&mut printer).is_empty());
    assert_eq!(texts(&printer, "retraction_length"), ["0.8", "0.6"]);
    assert_eq!(texts(&printer, "z_hop"), ["0.4", "0.2"]);
    // Not a retraction setting: left as the slots are.
    assert_eq!(texts(&printer, "nozzle_volume").len(), 7);
    // A standard nozzle on the left and a high-flow one on the right.
    let mut mixed = two_extruders_by_variant(r#""nozzle_volume_type": ["Standard", "High Flow"],"#);
    assert!(for_extruders(&mut mixed).is_empty());
    assert_eq!(texts(&mixed, "retraction_length"), ["0.8", "0.7"]);
    // A variant the left extruder has no slot for: its first, said.
    let mut tpu =
        two_extruders_by_variant(r#""nozzle_volume_type": ["TPU High Flow", "TPU High Flow"],"#);
    let notes = for_extruders(&mut tpu);
    assert_eq!(texts(&tpu, "retraction_length"), ["0.8", "1.2"]);
    assert_eq!(notes.len(), 1);
    assert!(notes[0].contains("extruder 1"));
}

#[test]
fn a_printer_with_a_value_per_extruder_is_left_as_it_is() {
    // Single nozzle (the Centauri Carbon), and four nozzles of one value
    // each (the U1).
    for json in [
        r#"{"single_extruder_multi_material": "1", "nozzle_diameter": ["0.4"], "retraction_length": ["0.8"]}"#,
        r#"{"single_extruder_multi_material": "0", "nozzle_diameter": ["0.4", "0.4", "0.4", "0.4"],
            "retraction_length": ["0.8", "0.8", "0.7", "0.8"]}"#,
        r#"{"single_extruder_multi_material": "0", "nozzle_diameter": ["0.4", "0.4"],
            "printer_extruder_id": ["1", "2"], "printer_extruder_variant": ["Direct Drive Standard", "Direct Drive Standard"],
            "retraction_length": ["0.8", "0.7"]}"#,
    ] {
        let printer = settings(json);
        let mut same = printer.clone();
        assert!(for_extruders(&mut same).is_empty());
        assert_eq!(same, printer);
    }
}

#[test]
fn a_filament_reads_the_process_at_its_flow_mode() {
    // A Snapmaker U1 process, as the presets have it.
    let mut u1 = settings(
        r#"{"process_flow_support": ["standard", "high_flow", "high_flow", "high_flow"],
            "outer_wall_speed": ["200", "500", "500", "500"], "slow_down_layers": ["1", "2", "3", "4"],
            "filament_diameter": ["1.75", "1.75", "1.75", "1.75"], "travel_speed": "500"}"#,
    );
    let speed = |settings: &Settings, filament: usize| {
        texts(&process_for(settings, filament), "outer_wall_speed")
    };
    for filament in 0..4 {
        assert_eq!(speed(&u1, filament), ["200"]);
        assert_eq!(
            texts(&process_for(&u1, filament), "slow_down_layers"),
            ["1"]
        );
    }
    u1.insert(
        "filament_volume_type",
        Value::Many(vec!["standard".into(), "high_flow".into()]),
    );
    assert_eq!(
        (speed(&u1, 0), speed(&u1, 1)),
        (vec!["200".into()], vec!["500".into()])
    );
    assert_eq!(speed(&u1, 2), ["200"]);
    // One value for all: nothing to choose.
    let one = settings(r#"{"outer_wall_speed": ["200"]}"#);
    assert!(matches!(process_for(&one, 3), Cow::Borrowed(_)));
}

#[test]
fn a_filament_reads_its_own_extruders_process_values() {
    // The H2D's seven slots, with nothing said of the nozzles fitted.
    let mut h2d = settings(
        r#"{"print_extruder_id": ["1", "1", "1", "2", "2", "2", "2"],
            "print_extruder_variant": ["Direct Drive Standard", "Direct Drive High Flow",
                "Direct Drive E3D High Flow", "Direct Drive Standard", "Direct Drive High Flow",
                "Direct Drive TPU High Flow", "Direct Drive E3D High Flow"],
            "extruder_variant_list": ["Direct Drive Standard,Direct Drive High Flow",
                "Direct Drive Standard,Direct Drive High Flow"],
            "filament_diameter": ["1.75", "1.75"], "filament_map": ["2", "1"]}"#,
    );
    // Every filament reads the first, on whichever extruder.
    let entries = |settings: &Settings| [0, 1].map(|filament| process_entry(settings, 7, filament));
    assert_eq!(entries(&h2d), [0, 0]);
    // With values for each extruder, its own of the same mode.
    h2d.insert("process_extruder_values", Value::One("1".into()));
    assert_eq!(entries(&h2d), [3, 0]);
    h2d.insert(
        "process_flow_support",
        Value::Many(vec!["standard".into(), "high_flow".into()]),
    );
    h2d.insert(
        "filament_volume_type",
        Value::Many(vec!["high_flow".into(), "high_flow".into()]),
    );
    assert_eq!(entries(&h2d), [4, 1]);
    // A list that is not one per slot goes by the mode alone.
    assert_eq!(process_entry(&h2d, 2, 0), 1);
    // A rack nozzle's own process.
    h2d.insert(
        "nozzle_filament_process_slot",
        Value::Many(vec!["-1".into(), "2".into()]),
    );
    assert_eq!(entries(&h2d), [4, 2]);
}

/// The H2C's hotend rates are laid out per (extruder, nozzle variant), three
/// for the left and two for the right, whose rack hotends cool twice as fast.
#[test]
fn an_extruder_reads_its_own_variants_entry() {
    let list = |values: &[&str]| -> Vec<String> { values.iter().map(|v| v.to_string()).collect() };
    let ids = list(&["1", "1", "1", "2", "2"]);
    let variants = list(&[
        "Direct Drive Standard",
        "Direct Drive High Flow",
        "Direct Drive TPU High Flow",
        "Direct Drive Standard",
        "Direct Drive High Flow",
    ]);
    let drive = list(&["Direct Drive", "Direct Drive"]);
    let entry = |volumes: &[&str], count: usize, extruder: usize| {
        let volumes = list(volumes);
        extruder_entry(
            |key| match key {
                "printer_extruder_id" => ids.as_slice(),
                "printer_extruder_variant" => variants.as_slice(),
                "extruder_type" => drive.as_slice(),
                "nozzle_volume_type" => volumes.as_slice(),
                _ => &[],
            },
            count,
            extruder,
        )
    };
    assert_eq!(entry(&["Standard", "Standard"], 5, 0), 0);
    assert_eq!(entry(&["Standard", "Standard"], 5, 1), 3);
    assert_eq!(entry(&["High Flow", "High Flow"], 5, 1), 4);
    // A kind the extruder has no value for: its first.
    assert_eq!(entry(&["Standard", "TPU High Flow"], 5, 1), 3);
    // A list per extruder is read as one.
    assert_eq!(entry(&["Standard", "Standard"], 2, 1), 1);
    assert_eq!(entry(&["Standard", "Standard"], 1, 1), 0);
}

#[test]
fn a_filaments_one_value_is_its_own_where_the_preset_writes_no_list() {
    let preset = |density: &str| {
        Settings::from_json(&format!(
            r#"{{"filament_diameter": "1.75", "filament_density": "{density}"}}"#
        ))
        .unwrap()
    };
    let (a, b) = (preset("1.24"), preset("1.04"));
    let (both, _) = for_filaments(&[("a", &a), ("b", &b)], 2, &[]);
    assert_eq!(both.texts("filament_diameter").unwrap(), ["1.75", "1.75"]);
    assert_eq!(both.texts("filament_density").unwrap(), ["1.24", "1.04"]);
    // One filament's settings stay as its preset writes them.
    let (one, _) = for_filaments(&[("a", &a)], 1, &[]);
    assert_eq!(one.text("filament_diameter"), Some("1.75"));
}

/// PrintConfig.cpp `filament_flow_variant_options`: a bump of the reference
/// that adds one fails here.
#[test]
fn the_settings_with_an_entry_per_flow_are_the_references() {
    let source = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../reference/EdgeSlicer/src/libslic3r/PrintConfig.cpp"),
    )
    .unwrap();
    let start = (source.find("& filament_flow_variant_options()")).expect("the list");
    let list = &source[start..start + source[start..].find("};").unwrap()];
    let listed: Vec<&str> = list
        .lines()
        .map(|line| line.split("//").next().unwrap_or(""))
        .flat_map(|line| line.split('"').skip(1).step_by(2))
        .collect();
    assert_eq!(listed, FILAMENT_FLOW_VARIANT_KEYS);
}

#[test]
fn a_packed_project_older_than_a_setting_keeps_its_one_entry_per_filament() {
    let mut project = settings(
        r#"{"filament_flow_step_size": ["2", "1"],
            "filament_flow_support": ["standard", "high_flow", "standard"],
            "filament_max_print_speed": ["0", "120", "80"],
            "filament_bridge_speed": ["25", "30"]}"#,
    );
    unpack_flow_variants(&mut project, &[Flow::HighFlow, Flow::Standard]);
    assert_eq!(texts(&project, "filament_max_print_speed"), ["120", "80"]);
    assert_eq!(texts(&project, "filament_bridge_speed"), ["25", "30"]);
}

#[test]
fn a_nozzle_reads_the_place_that_fits_it_best() {
    let mut process = Settings::from_json(
        r#"{"print_extruder_id": ["0", "0", "0", "2"],
            "print_extruder_variant": ["Direct Drive Standard", "Direct Drive Standard",
                "Direct Drive High Flow", "Direct Drive E3D High Flow"],
            "print_extruder_nozzle_diameter": ["0.4", "0.6", "0.4", "0.4"]}"#,
    )
    .unwrap();
    assert!(reads_by_tool(&process));
    let of = |process: &Settings, tool, size, mode| place_for(process, tool, size, mode);
    assert_eq!(of(&process, 0, 0.4, "standard"), Some(0));
    assert_eq!(of(&process, 0, 0.4, "high_flow"), Some(2));
    assert_eq!(of(&process, 0, 0.6, "high_flow"), Some(1), "size over flow");
    assert_eq!(of(&process, 1, 0.4, "standard"), Some(3), "tool over flow");
    assert_eq!(of(&process, 1, 0.6, "standard"), Some(1));
    assert_eq!(of(&process, 0, 0.8, "standard"), None);
    // Without a size it takes the printer's asking for it.
    process.insert(
        "print_extruder_nozzle_diameter",
        Value::Many(vec!["0".into()]),
    );
    assert!(!reads_by_tool(&process));
    process.insert("tool_slot_model", Value::One("1".into()));
    assert!(reads_by_tool(&process));
    assert_eq!(of(&process, 1, 0.8, "standard"), Some(3));
    // A filament's own settings with its nozzle's size alone.
    process.insert("nozzle_diameter", Value::One("0.4".into()));
    let numbers = || Value::Many(vec!["1".into(), "2".into(), "2".into()]);
    process.insert("filament_diameter", numbers());
    process.insert("filament_map", numbers());
    assert_eq!([0, 1].map(|at| process_entry(&process, 4, at)), [0, 3]);
}
