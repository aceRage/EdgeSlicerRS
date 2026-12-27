use super::*;

fn profiles() -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../reference/EdgeSlicer/resources/profiles")
}

const PROCESS: &str = "0.20mm Standard @Snapmaker U1 (0.4 nozzle)";
const PRINTER: &str = "Snapmaker U1 (0.4 nozzle)";
const PLA: &str = "Snapmaker PLA SnapSpeed @U1";

/// A U1's project with two filaments of one preset.
fn u1(more: &str) -> Settings {
    Settings::from_json(&format!(
        r##"{{"filament_diameter": ["1.75", "1.75"], "nozzle_diameter": ["0.4", "0.4", "0.4", "0.4"],
            "filament_colour": ["#FFFFFF", "#000000"], "printer_settings_id": "{PRINTER}",
            "print_settings_id": "{PROCESS}", "filament_settings_id": ["{PLA}", "{PLA}"]{more}}}"##
    ))
    .unwrap()
}

fn installed(kind: Kind, name: &str) -> Settings {
    find(&profiles(), kind, name).expect("a vendor's").1
}

#[test]
fn what_is_not_said_to_be_changed_follows_the_installed_preset() {
    let process = installed(Kind::Process, PROCESS);
    let project = u1(
        r#", "wall_loops": "7", "sparse_infill_density": "33%", "brim_width": "77",
        "different_settings_to_system": ["wall_loops", "", "", ""]"#,
    );
    let (now, replaced) = caught_up(&project, &profiles());
    assert_eq!(now.text("wall_loops"), Some("7"), "said to be changed");
    for key in ["sparse_infill_density", "brim_width"] {
        assert_eq!(now.text(key), process.text(key), "{key}");
    }
    let [one] = &replaced[..] else {
        panic!("{replaced:?}");
    };
    assert_eq!((one.kind, one.filament), (Kind::Process, None));
    assert_eq!(one.preset, PROCESS);
    assert_eq!(one.keys, ["brim_width", "sparse_infill_density"]);
    // Once more, there is nothing left to do.
    assert_eq!(caught_up(&now, &profiles()), (now, Vec::new()));
}

#[test]
fn a_project_saved_with_these_very_profiles_keeps_its_values() {
    let (vendor, _) = find(&profiles(), Kind::Process, PROCESS).unwrap();
    let project = u1(&format!(
        r#", "wall_loops": "7", "profile_vendor_versions": ["{}={}"]"#,
        vendor.name(),
        vendor.preset_version()
    ));
    assert_eq!(caught_up(&project, &profiles()), (project, Vec::new()));
}

#[test]
fn each_filament_follows_its_own_preset() {
    let preset = installed(Kind::Filament, PLA);
    let was = entries(preset.unnoted("nozzle_temperature").unwrap())[0].clone();
    let project = u1(r#", "nozzle_temperature": ["199", "198"],
        "different_settings_to_system": ["", "nozzle_temperature", "", ""]"#);
    let (now, replaced) = caught_up(&project, &profiles());
    assert_eq!(
        now.texts("nozzle_temperature"),
        Some(&["199".to_owned(), was][..])
    );
    let [one] = &replaced[..] else {
        panic!("{replaced:?}");
    };
    assert_eq!((one.kind, one.filament), (Kind::Filament, Some(2)));
}

#[test]
fn a_process_named_otherwise_and_one_of_the_persons_own() {
    // One that is not among the vendors' and names none it inherits.
    let project = u1(r#", "wall_loops": "7""#);
    let own = |parents: &str| {
        let mut own = project.clone();
        own.insert("print_settings_id", Value::One("Mine".into()));
        own.insert(
            "inherits_group",
            Value::Many([parents, "", "", ""].map(str::to_owned).to_vec()),
        );
        caught_up(&own, &profiles()).1
    };
    assert_eq!(own(""), []);
    let replaced = own(PROCESS);
    assert_eq!(replaced[0].preset, "Mine");
    assert_eq!(replaced[0].keys, ["wall_loops"]);
}

#[test]
fn code_that_did_not_come_with_the_profiles_is_named() {
    assert_eq!(own_code(&u1(""), &profiles()), OwnCode::default());
    // The printer's too, which the reference leaves out.
    let changed = u1(
        r#", "different_settings_to_system": ["", "", "filament_start_gcode", "machine_start_gcode;nozzle_diameter"]"#,
    );
    assert_eq!(
        own_code(&changed, &profiles()).codes,
        ["filament_start_gcode", "machine_start_gcode"]
    );
    let mut mine = u1("");
    mine.insert("printer_settings_id", Value::One("Home made".into()));
    assert_eq!(own_code(&mine, &profiles()).presets, ["Home made"]);
}

#[test]
fn a_persons_own_preset_lists_what_it_has_other_than_its_parent() {
    let mut own = installed(Kind::Process, PROCESS);
    assert_eq!(
        changed_from_parent(&own, Kind::Process, &profiles()),
        Vec::<String>::new()
    );
    own.remove("instantiation");
    own.insert("from", Value::One("User".into()));
    own.insert("inherits", Value::One(PROCESS.into()));
    own.insert("wall_loops", Value::One("7".into()));
    assert_eq!(
        changed_from_parent(&own, Kind::Process, &profiles()),
        ["wall_loops"]
    );
}
